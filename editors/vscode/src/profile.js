// "Profile" above `fn main`: builds with `water build --profile`, runs the program in the terminal, and then shows the time behind
// each line, until it is hidden or there is a newer one.
const { execFile } = require('node:child_process')
const fs = require('node:fs')
const path = require('node:path')
const vscode = require('vscode')
const handrails = require('./handrails')

let shown  // { busy, files: a map from the path to its lines }
let style, status

const time = ns => ns >= 1e9 ? `${(ns / 1e9).toFixed(2)} s` : ns >= 1e6 ? `${Math.round(ns / 1e6)} ms` : `${Math.round(ns / 1e3)} µs`
const share = ns => ns / shown.busy

function draw(editor) {
  const lines = shown?.files.get(editor.document.uri.fsPath) || []
  editor.setDecorations(style, lines.filter(l => share(l.all) >= 0.005 && l.line <= editor.document.lineCount).map(l => {
    const end = editor.document.lineAt(l.line - 1).range.end
    const hover = new vscode.MarkdownString(`${time(l.own)} in this line itself, ${time(l.all)} with the functions that it calls.`)
    if (l.copied >= 1 << 20) hover.appendText(` It copied ${Math.round(l.copied / (1 << 20))} MB.`)
    if (l.mostly) hover.appendText(` Mostly ${l.mostly}.`)
    return {
      range: new vscode.Range(l.line - 1, 0, l.line - 1, end.character),
      hoverMessage: hover,
      renderOptions: { after: { contentText: `${time(l.all)}  ${Math.round(share(l.all) * 100)}%`, fontWeight: share(l.own) >= 0.1 ? 'bold' : 'normal' } }
    }
  }))
}
function show(next) {
  shown = next
  vscode.window.visibleTextEditors.forEach(draw)
  if (next) {
    status.text = `$(flame) ${time(next.busy)}`
    status.show()
  } else status.hide()
}

// The times stay with their lines while somebody edits the file.
function moved({ document, contentChanges }) {
  const lines = shown?.files.get(document.uri.fsPath)
  if (!lines) return
  let now = lines
  for (const { range, text } of contentChanges) {
    const more = text.split('\n').length - 1 - (range.end.line - range.start.line)
    // At the start of a line, a change is only about what comes before the line.
    const first = range.start.line + (range.start.character === 0 && (more || !range.isSingleLine) ? 0 : 1)
    now = now.filter(l => l.line - 1 < first || l.line - 1 >= range.end.line).map(l => l.line - 1 < first ? l : { ...l, line: l.line + more })
  }
  shown.files.set(document.uri.fsPath, now)
  vscode.window.visibleTextEditors.filter(e => e.document === document).forEach(draw)
}

const run = (command, args, options) => new Promise(done => execFile(command, args, { maxBuffer: 1 << 28, ...options }, (error, stdout, stderr) =>
  done({ error, stdout, text: (stderr + stdout).trim() || String(error?.message) })))

exports.register = (context, compiler, output) => {
  style = vscode.window.createTextEditorDecorationType({
    after: { margin: '0 0 0 3em', color: new vscode.ThemeColor('editorCodeLens.foreground') },
    rangeBehavior: vscode.DecorationRangeBehavior.ClosedClosed
  })
  status = vscode.window.createStatusBarItem(vscode.StatusBarAlignment.Left)
  status.tooltip = 'What the profile of the program counted. Click to hide it.'
  status.command = 'water.hideProfile'

  async function profile(uri) {
    if (!vscode.workspace.isTrusted) throw new Error('Water runs programs only in folders that you trust.')
    await vscode.workspace.save(uri)
    const water = compiler()
    const cwd = vscode.workspace.getWorkspaceFolder(uri)?.uri.fsPath || path.dirname(uri.fsPath)
    const dir = path.join(context.globalStorageUri.fsPath, 'profile')
    fs.mkdirSync(dir, { recursive: true })
    const exe = path.join(dir, path.basename(uri.fsPath, '.water').replace(/[^\w.-]/g, '_'))
    const samples = exe + '.samples'
    const flags = handrails.flags()
    const made = await vscode.window.withProgress({ location: vscode.ProgressLocation.Window, title: 'Building for a profile' },
      () => run(water, ['build', '--profile', ...flags, uri.fsPath, '-o', exe], { cwd }))
    const failed = text => {
      output.error(text)
      vscode.window.showErrorMessage('There is no profile. The output of Water says why.', 'Show').then(yes => yes && output.show(true))
    }
    if (made.error) return failed(made.text)

    const what = new vscode.ProcessExecution(exe, [], { cwd, env: { WATER_PROFILE: samples } })
    const task = new vscode.Task({ type: 'process' }, vscode.TaskScope.Workspace, 'Profile ' + path.basename(uri.fsPath), 'water', what)
    task.presentationOptions = { clear: true, showReuseMessage: false }
    // A short program can be over before `executeTask` says which one it is.
    const ended = new Set()
    let mine, done
    const over = new Promise(yes => { done = yes })
    const ends = vscode.tasks.onDidEndTask(e => { ended.add(e.execution); if (e.execution === mine) done() })
    try {
      mine = await vscode.tasks.executeTask(task)
      if (!ended.has(mine)) await over
    } finally {
      ends.dispose()
    }
    const read = await run(water, ['profile', '--json', samples], { cwd })
    if (read.error) return failed(read.text)
    const { busy, lines } = JSON.parse(read.stdout)
    if (!lines.length) return void vscode.window.showInformationMessage('The program ended before there was anything to count.')
    const files = new Map()
    for (const l of lines) files.set(l.file, [...files.get(l.file) || [], l])
    show({ busy, files })
    return shown.files
  }
  context.subscriptions.push(
    style, status,
    vscode.commands.registerCommand('water.profile', profile),
    vscode.commands.registerCommand('water.hideProfile', () => show(undefined)),
    vscode.window.onDidChangeVisibleTextEditors(all => all.forEach(draw)),
    vscode.workspace.onDidChangeTextDocument(moved)
  )
}
