// "Expand macro": the code that a macro call stands for, in a read-only view beside the text.
const vscode = require('vscode')

const SCHEME = 'water-expansion'

exports.register = (context, client) => {
  const texts = new Map()
  const changed = new vscode.EventEmitter()
  const place = p => new vscode.Position(p.line, p.character)

  async function expand(uri, position) {
    const editor = vscode.window.activeTextEditor
    // A link in a hover says where. The command itself means the cursor.
    const from = uri ? vscode.Uri.parse(uri) : editor?.document.uri
    const at = position ? place(position) : editor?.selection.active
    if (!vscode.workspace.isTrusted) return vscode.window.showInformationMessage('Macros run only in folders that you trust.')
    if (!client()) return vscode.window.showWarningMessage('The language server of Water does not run.')
    if (!from || from.scheme !== 'file' || !at) return vscode.window.showInformationMessage('Put the cursor on a macro call in a Water file.')
    let made
    try {
      made = await client().sendRequest('water/expandMacro', { textDocument: { uri: from.toString() }, position: { line: at.line, character: at.character } })
    } catch (error) {
      return vscode.window.showErrorMessage(`The macro could not be expanded: ${error.message}`)
    }
    if (!made) return vscode.window.showInformationMessage('There is no macro call at the cursor.')
    // One view for all calls, so that they do not pile up
    const view = vscode.Uri.from({ scheme: SCHEME, path: '/Macro expansion.water' })
    const file = vscode.workspace.asRelativePath(from)
    texts.set(view.path, `# \`${made.name}\` in ${file}:${at.line + 1}, with all macros expanded\n\n${made.expansion}`)
    changed.fire(view)
    await vscode.commands.executeCommand('editor.action.hideHover')
    const doc = await vscode.workspace.openTextDocument(view)
    const shown = vscode.window.visibleTextEditors.find(e => e.document.uri.toString() === view.toString())
    const it = await vscode.window.showTextDocument(doc, { viewColumn: shown?.viewColumn || vscode.ViewColumn.Beside, preserveFocus: true, preview: true })
    it.revealRange(new vscode.Range(0, 0, 0, 0))
  }

  context.subscriptions.push(
    changed,
    vscode.workspace.registerTextDocumentContentProvider(SCHEME, { onDidChange: changed.event, provideTextDocumentContent: uri => texts.get(uri.path) || '' }),
    vscode.commands.registerCommand('water.expandMacro', expand)
  )
}
