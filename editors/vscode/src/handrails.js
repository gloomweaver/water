// The switch for `--no-handrails`: functions use `io`, `fs` and the other capabilities without taking them as parameters.
// It is no setting, because those can come with a folder that somebody else made.
const vscode = require('vscode')

const KEY = 'handrailsOff'
const FLAG = '--no-handrails'
let context, status

const off = () => !!context && vscode.workspace.isTrusted && context.workspaceState.get(KEY, false)

// The options for the compiler: those of the settings, and the switch
exports.flags = own => [...(own || vscode.workspace.getConfiguration('water').get('flags')).filter(x => x !== FLAG), ...off() ? [FLAG] : []]

function show() {
  vscode.commands.executeCommand('setContext', 'water.handrailsOff', off())
  if (off()) status.show()
  else status.hide()
}

exports.register = (its, changed) => {
  context = its
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left)
  status.text = '$(unlock) Handrails off'
  status.tooltip = 'Water code here uses capabilities without taking them as parameters, and programs run without the lockdown. Click to switch the handrails back on.'
  status.backgroundColor = new vscode.ThemeColor('statusBarItem.warningBackground')
  status.command = 'water.handrailsOn'
  const set = async value => {
    if (value && !vscode.workspace.isTrusted) return void vscode.window.showInformationMessage('The handrails can be switched off only in folders that you trust.')
    await context.workspaceState.update(KEY, value || undefined)
    show()
    changed()
  }
  context.subscriptions.push(
    status,
    vscode.commands.registerCommand('water.handrailsOff', () => set(true)),
    vscode.commands.registerCommand('water.handrailsOn', () => set(false)),
    vscode.workspace.onDidGrantWorkspaceTrust(show)
  )
  show()
}
