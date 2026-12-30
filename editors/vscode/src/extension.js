// Starts `water lsp` and connects it to the editor. Everything about the language itself is in the compiler.
const { execFile } = require('node:child_process')
const vscode = require('vscode')
const { LanguageClient } = require('vscode-languageclient/node')

let client
let output

const settings = () => vscode.workspace.getConfiguration('water')
const options = () => ({ flags: settings().get('flags'), hints: { types: settings().get('hints.types'), capabilities: settings().get('hints.capabilities') } })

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

async function start() {
  if (!vscode.workspace.isTrusted) return
  const path = settings().get('path') || 'water'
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
    synchronize: { fileEvents: watcher },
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
  await restart()
}
exports.deactivate = () => last.then(stop)
