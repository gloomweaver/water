// Starts `water lsp` and connects it to the editor. Everything about the language itself is in the compiler.
const { execFile } = require('node:child_process')
const fs = require('node:fs')
const vscode = require('vscode')
const { LanguageClient } = require('vscode-languageclient/node')
const debug = require('./debug')
const expand = require('./expand')
const handrails = require('./handrails')
const profile = require('./profile')

let client
let output

const settings = () => vscode.workspace.getConfiguration('water')
const options = () => ({ links: true, flags: handrails.flags(), proofs: { background: settings().get('proofs.background') }, hints: { types: settings().get('hints.types'), capabilities: settings().get('hints.capabilities'), copies: settings().get('hints.copies') } })

// In a folder that nobody trusts, the server gets this option and starts no other program. Compilers that do not know it would ignore
// it and run the macros, so there they do not start at all.
const STILL = '--no-macros'

// Where the compiler would be, if it is in none of the folders
const NOWHERE = '/usr/local/bin/water'

// What is wrong with this compiler, or nothing. Without arguments it prints its commands.
function problem(path) {
  return new Promise(done => {
    execFile(path, [], { timeout: 10000 }, (error, stdout, stderr) => {
      if (error?.code === 'ENOENT' && path === NOWHERE) done('There is no `water` in PATH. Install the compiler, or say in the settings where it is.')
      else if (error && typeof error.code === 'string') done(`Cannot run the Water compiler \`${path}\` (${error.code}).`)
      else if (!/^ +lsp /m.test(stdout + stderr)) done(`\`${path}\` is a Water compiler without \`water lsp\`. Editor support needs a newer one.`)
      else if (!vscode.workspace.isTrusted && !(stdout + stderr).includes(STILL)) done(`This Water compiler is too old for a folder that you do not trust, so there is only highlighting.`)
      else done()
    })
  })
}

// An editor that was not started from a terminal may not have Homebrew's folder in its PATH.
function compiler() {
  const path = settings().get('path') || 'water'
  if (path !== 'water') return path
  // Only whole paths, so that no project can bring its own `water`
  const dirs = [...(process.env.PATH || '').split(':').filter(dir => dir.startsWith('/')), '/opt/homebrew/bin', '/home/linuxbrew/.linuxbrew/bin']
  return dirs.map(dir => `${dir}/water`).find(p => fs.existsSync(p)) || NOWHERE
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
  const trusted = vscode.workspace.isTrusted
  const path = compiler()
  const wrong = await problem(path)
  if (wrong) {
    output.warn(wrong)
    if (!trusted) return
    vscode.window.showWarningMessage(wrong, 'Open Settings').then(choice => {
      if (choice) vscode.commands.executeCommand('workbench.action.openSettings', 'water.path')
    })
    return
  }
  const watcher = vscode.workspace.createFileSystemWatcher('**/*.water')
  const it = new LanguageClient('water', 'Water', { command: path, args: trusted ? ['lsp'] : ['lsp', STILL] }, {
    documentSelector: [{ scheme: 'file', language: 'water' }],
    initializationOptions: options(),
    outputChannel: output,
    // Hovering over a macro call offers a link to its whole expansion.
    markdown: { isTrusted: { enabledCommands: ['water.expandMacro'] } },
    synchronize: { fileEvents: watcher },
    middleware: {
      provideCompletionItem: inBreakpoint,
      provideCodeLenses: (doc, token, next) => vscode.workspace.getConfiguration('water', doc).get('codeLens') ? next(doc, token) : []
    },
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

// The server takes new options while it runs.
const tell = () => client?.sendNotification('workspace/didChangeConfiguration', { settings: { water: options() } })

// Enter and Tab indent as far as `fmt:` in project.water says. Compilers that do not know the question keep the usual 2.
async function indent(editor) {
  if (!client || editor?.document.languageId !== 'water' || editor.document.uri.scheme !== 'file') return
  const size = await client.sendRequest('water/indent', { textDocument: { uri: editor.document.uri.toString() } }).catch(() => null)
  if (size) editor.options = { tabSize: size, indentSize: size, insertSpaces: true }
}
const indentAll = () => Promise.all(vscode.window.visibleTextEditors.map(indent))
// After a change of project.water, here or by another program. First the server hears of it, from the client.
let waiting
const indentSoon = () => {
  clearTimeout(waiting)
  waiting = setTimeout(indentAll, 100)
}

// One start or stop at a time
let last = Promise.resolve()
const restart = () => (last = last.then(stop).then(start).then(indentAll))

exports.activate = async context => {
  output = vscode.window.createOutputChannel('Water', { log: true })
  const project = vscode.workspace.createFileSystemWatcher('**/project.water')
  const isProject = doc => doc.fileName.endsWith('/project.water')
  context.subscriptions.push(
    output,
    vscode.commands.registerCommand('water.restart', restart),
    // From a function to its proof
    vscode.commands.registerCommand('water.goto', (uri, at) => {
      const place = new vscode.Position(at.line, at.character)
      return vscode.window.showTextDocument(vscode.Uri.parse(uri), { selection: new vscode.Range(place, place) })
    }),
    vscode.workspace.onDidGrantWorkspaceTrust(restart),
    vscode.window.onDidChangeVisibleTextEditors(indentAll),
    project,
    project.onDidCreate(indentSoon),
    project.onDidChange(indentSoon),
    project.onDidDelete(indentSoon),
    // VS Code can have an old text of it for a while after it changed on disk, and the server takes that one.
    vscode.workspace.onDidChangeTextDocument(e => isProject(e.document) && indentSoon()),
    vscode.workspace.onDidCloseTextDocument(doc => isProject(doc) && indentSoon()),
    vscode.workspace.onDidChangeConfiguration(e => {
      if (e.affectsConfiguration('water.path')) restart()
      else if (e.affectsConfiguration('water')) tell()
    })
  )
  handrails.register(context, tell)
  debug.register(context, compiler, output, complete)
  expand.register(context, () => client)
  profile.register(context, compiler, output)
  await restart()
}
exports.deactivate = () => last.then(stop)
