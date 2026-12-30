// Starts `water lsp` and connects it to the editor. Everything about the language itself is in the compiler.
const { execFile } = require('node:child_process')
const fs = require('node:fs')
const vscode = require('vscode')
const { LanguageClient } = require('vscode-languageclient/node')
const debug = require('./debug')
const expand = require('./expand')

let client
let output

const settings = () => vscode.workspace.getConfiguration('water')
const options = () => ({ links: true, flags: settings().get('flags'), hints: { types: settings().get('hints.types'), capabilities: settings().get('hints.capabilities') } })

// What is wrong with this compiler, or nothing. Without arguments it prints its commands.
function problem(path) {
  return new Promise(done => {
    execFile(path, [], { timeout: 10000 }, (error, stdout, stderr) => {
      if (error && typeof error.code === 'string') done(`Cannot run the Water compiler \`${path}\` (${error.code}).`)
      else if (!/^ +lsp /m.test(stdout + stderr)) done(`\`${path}\` is a Water compiler without \`water lsp\`. Editor support needs a newer one.`)
      else done()
    })
  })
}

// An editor that was not started from a terminal may not have Homebrew's folder in its PATH.
function compiler() {
  const path = settings().get('path') || 'water'
  if (path !== 'water') return path
  const inPath = (process.env.PATH || '').split(':').some(dir => dir && fs.existsSync(`${dir}/water`))
  return inPath ? path : ['/opt/homebrew/bin/water', '/home/linuxbrew/.linuxbrew/bin/water'].find(p => fs.existsSync(p)) || path
}

// What an expression can go on with that a debugger evaluates before `line`. See `in_debugger` in the compiler.
async function complete(uri, line, text, paths) {
  if (!client) return []
  await vscode.workspace.openTextDocument(uri)
  return await client.sendRequest('water/completeExpression', { textDocument: { uri: uri.toString() }, line, text, paths }) || []
}

// For the condition of a breakpoint, VS Code asks what fits at the start of its line, and does not say what was typed there. So whole
// paths are on offer, such as `user.name`. Nobody types at the start of a line that has an indentation.
async function inBreakpoint(doc, position, context, token, next) {
  const line = doc.lineAt(position.line).text
  if (position.character > 0 || !/^\s+\S/.test(line)) return next(doc, position, context, token)
  const found = await complete(doc.uri, position.line, '', true).catch(() => [])
  return found.map(x => Object.assign(new vscode.CompletionItem(x.label, x.kind - 1), { detail: x.detail, sortText: x.sortText }))
}

async function start() {
  if (!vscode.workspace.isTrusted) return
  const path = compiler()
  const wrong = await problem(path)
  if (wrong) {
    output.warn(wrong)
    vscode.window.showWarningMessage(wrong, 'Open Settings').then(choice => {
      if (choice) vscode.commands.executeCommand('workbench.action.openSettings', 'water.path')
    })
    return
  }
  const watcher = vscode.workspace.createFileSystemWatcher('**/*.water')
  const it = new LanguageClient('water', 'Water', { command: path, args: ['lsp'] }, {
    documentSelector: [{ scheme: 'file', language: 'water' }],
    initializationOptions: options(),
    outputChannel: output,
    // Hovering over a macro call offers a link to its whole expansion.
    markdown: { isTrusted: { enabledCommands: ['water.expandMacro'] } },
    synchronize: { fileEvents: watcher },
    middleware: { provideCompletionItem: inBreakpoint },
    // Text that crashes the compiler is gone with the next change, so it is worth trying again.
    connectionOptions: { maxRestartCount: 20 }
  })
  client = it
  try {
    await it.start()
  } catch (error) {
    output.error(String(error))
  }
}

async function stop() {
  const old = client
  client = undefined
  if (old) await old.dispose().catch(error => output.error(String(error)))
}

// One start or stop at a time
let last = Promise.resolve()
const restart = () => (last = last.then(stop).then(start))

exports.activate = async context => {
  output = vscode.window.createOutputChannel('Water', { log: true })
  context.subscriptions.push(
    output,
    vscode.commands.registerCommand('water.restart', restart),
    vscode.workspace.onDidGrantWorkspaceTrust(restart),
    vscode.workspace.onDidChangeConfiguration(e => {
      if (e.affectsConfiguration('water.path')) restart()
      else if (e.affectsConfiguration('water') && client) client.sendNotification('workspace/didChangeConfiguration', { settings: { water: options() } })
    })
  )
  debug.register(context, compiler, output, complete)
  expand.register(context, () => client)
  await restart()
}
exports.deactivate = () => last.then(stop)
