// Runs inside VS Code. It asks the editor, not the server, so it sees what a person would see.
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')
const vscode = require('vscode')
const debug = require('./debug')

const run = (command, ...args) => vscode.commands.executeCommand(command, ...args)
// VS Code gives up a question if the text or its problems change meanwhile. Then `until` asks again.
const canceled = e => {
  if (e.message !== 'Canceled') throw e
  return []
}
async function until(what, get) {
  for (let i = 0; i < 150; i++) {
    const x = await get()
    if (x) return x
    await new Promise(done => setTimeout(done, 100))
  }
  throw new Error(`waited too long for ${what}`)
}

exports.run = async () => {
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath
  const uri = vscode.Uri.file(path.join(folder, 'main.water'))
  const doc = await vscode.workspace.openTextDocument(uri)
  let editor = await vscode.window.showTextDocument(doc)
  const at = (text, add = 0) => {
    const i = doc.getText().indexOf(text)
    assert(i >= 0, `no ${text}`)
    return doc.positionAt(i + add)
  }
  const errors = () => vscode.languages.getDiagnostics(uri)
  const code = wanted => until(wanted, () => errors().find(d => d.code === wanted))
  const change = (from, to) => editor.edit(e => e.replace(new vscode.Range(at(from), at(from, from.length)), to))
  const profile = {
    async 'profile: times behind the lines, which move with them'() {
      const hot = vscode.Uri.file(path.join(folder, 'hot.water'))
      const e = await vscode.window.showTextDocument(hot)
      const lens = (await run('vscode.executeCodeLensProvider', hot)).find(l => l.command.title === 'Profile')
      const files = await run(lens.command.command, ...lens.command.arguments)
      const own = () => files.get(hot.fsPath).toSorted((a, b) => b.own - a.own)[0].line
      const line = own()
      assert([4, 5].includes(line), JSON.stringify(files.get(hot.fsPath)))
      const call = files.get(hot.fsPath).find(l => l.line === 9)
      assert(call.all > call.own * 5, JSON.stringify(call))
      await e.edit(b => b.insert(new vscode.Position(2, 0), '\n\n'))
      assert.equal(own(), line + 2)
      await e.edit(b => b.delete(new vscode.Range(0, 0, 1, 0)))
      assert.equal(own(), line + 1)
      await e.edit(b => b.insert(e.document.lineAt(own() - 1).range.end, '  # hot'))
      assert.equal(own(), line + 1)
      await run('water.hideProfile')
      await run('workbench.action.revertAndCloseActiveEditor')
    }
  }
  const tests = {
    async 'the language is known'() {
      assert.equal(doc.languageId, 'water')
    },
    async 'names of a C header'() {
      const file = vscode.Uri.file(path.join(folder, 'c.water'))
      const text = '#import "stdlib.h" as c\n\nfn main(ffi: cap Ffi.Unsafe):\n  let _ = c.abs(-1)\n'
      await vscode.workspace.fs.writeFile(file, Buffer.from(text))
      const other = await vscode.workspace.openTextDocument(file)
      await vscode.window.showTextDocument(other)
      const place = other.positionAt(text.indexOf('c.abs') + 2)
      const item = await until('the names', async () => (await run('vscode.executeCompletionItemProvider', file, place, '.')).items.find(i => (i.label.label || i.label) === 'abs'))
      assert(item.detail.startsWith('fn abs('), JSON.stringify(item))
      const [h] = await run('vscode.executeHoverProvider', file, place)
      assert(h.contents[0].value.includes('abs'), h.contents[0].value)
      const [to] = await run('vscode.executeDefinitionProvider', file, place)
      // Newer SDKs of macOS have it in `_stdlib.h`, which `stdlib.h` includes.
      assert.match(path.basename((to.uri || to.targetUri).fsPath), /^_?stdlib\.h$/)
      await run('workbench.action.closeActiveEditor')
      await vscode.workspace.fs.delete(file)
      editor = await vscode.window.showTextDocument(doc)
    },
    async 'handrails: off and on without a new server'() {
      const file = vscode.Uri.file(path.join(folder, 'open.water'))
      await vscode.workspace.fs.writeFile(file, Buffer.from('fn main():\n  io.print("a")\n'))
      await vscode.window.showTextDocument(file)
      const wrong = () => vscode.languages.getDiagnostics(file).length
      await until('the error', wrong)
      await run('water.handrailsOff')
      await until('no error', () => !wrong())
      await run('water.handrailsOn')
      await until('the error again', wrong)
      await run('workbench.action.closeActiveEditor')
      await vscode.workspace.fs.delete(file)
      editor = await vscode.window.showTextDocument(doc)
    },
    async 'new lines are indented as project.water says'() {
      const settings = vscode.Uri.file(path.join(folder, 'project.water'))
      const save = async text => {
        await vscode.workspace.fs.writeFile(settings, Buffer.from('project:\n  name: "a"\n'))
        const file = await vscode.workspace.openTextDocument(settings)
        const e = await vscode.window.showTextDocument(file)
        await e.edit(b => b.insert(new vscode.Position(2, 0), text))
        await file.save()
        await run('workbench.action.closeActiveEditor')
        editor = await vscode.window.showTextDocument(doc)
      }
      await save('fmt:\n  indent: 4\n')
      await until('4 spaces', () => editor.options.tabSize === 4)
      await save('')
      await until('2 spaces', () => editor.options.tabSize === 2)
      // Another program changes the file, such as `git checkout`.
      fs.writeFileSync(settings.fsPath, 'project:\n  name: "a"\nfmt:\n  indent: 3\n')
      await until('3 spaces', () => editor.options.tabSize === 3)
      fs.rmSync(settings.fsPath)
      await until('the usual 2 spaces', () => editor.options.tabSize === 2)
    },
    async 'warnings, and a repair'() {
      const d = await code('W003')
      const fix = await until('a repair', async () =>
        (await run('vscode.executeCodeActionProvider', uri, d.range).then(all => all, canceled)).find(a => a.title.includes('let')))
      await vscode.workspace.applyEdit(fix.edit)
      await until('the repair', () => !errors().some(x => x.code === 'W003'))
      assert(doc.getText().includes('let same'))
    },
    async 'errors come and go while typing'() {
      await change('b.area()', 'b.aera()')
      const d = await code('E101')
      assert.equal(doc.getText(d.range).slice(0, 1), 'b')
      await change('b.aera()', 'b.area()')
      await until('no errors', () => !errors().some(x => x.severity === 0))
    },
    async 'definition in another file'() {
      const [to] = await run('vscode.executeDefinitionProvider', uri, at('grow', 1))
      assert.equal(path.basename((to.uri || to.targetUri).fsPath), 'shapes.water')
    },
    async 'definition in the standard library'() {
      const [to] = await run('vscode.executeDefinitionProvider', uri, at('.map', 1))
      const lib = await vscode.workspace.openTextDocument(to.uri || to.targetUri)
      assert(lib.lineAt((to.range || to.targetRange).start.line).text.startsWith('fn list_map'))
    },
    async 'hover'() {
      const [h] = await run('vscode.executeHoverProvider', uri, at('grow', 1))
      assert(h.contents[0].value.includes('fn grow(self: inout Self, by: Int)'))
    },
    async 'a macro expands beside the code, and in its hover'() {
      const file = vscode.Uri.file(path.join(folder, 'macros.water'))
      const other = await vscode.workspace.openTextDocument(file)
      const place = other.positionAt(other.getText().indexOf('@json') + 2)
      const h = await until('the hover', async () => (await run('vscode.executeHoverProvider', file, place))[0])
      const text = h.contents[0].value
      assert(text.includes('Expands to') && text.includes('fn json(self) -> Str:'), text)
      assert(h.contents[0].isTrusted?.enabledCommands.includes('water.expandMacro'), 'the link is not trusted')
      // The link does what a click on it would do.
      const args = JSON.parse(decodeURIComponent(text.match(/\(command:water\.expandMacro\?(.*)\)/)[1]))
      await run('water.expandMacro', ...args)
      const views = () => vscode.window.visibleTextEditors.filter(e => e.document.uri.scheme === 'water-expansion')
      assert.equal(views().length, 1)
      assert.equal(views()[0].document.languageId, 'water')
      assert(views()[0].document.getText().includes('  fn json(self) -> Str:\n'), views()[0].document.getText())
      // With the cursor, on text that is not saved
      const e = await vscode.window.showTextDocument(other, vscode.ViewColumn.One)
      await e.edit(x => x.insert(other.positionAt(other.getText().indexOf('  age: Int')), '  city: Str\n'))
      e.selection = new vscode.Selection(place, place)
      await run('water.expandMacro')
      await until('the new field', () => views().length === 1 && views()[0].document.getText().includes('"\\"city\\": "'))
      await run('workbench.action.files.revert')
      editor = await vscode.window.showTextDocument(doc, vscode.ViewColumn.One)
    },
    async 'type hints and passed capabilities'() {
      const hints = await run('vscode.executeInlayHintProvider', uri, new vscode.Range(0, 0, doc.lineCount, 0))
      const labels = hints.map(h => typeof h.label === 'string' ? h.label : h.label.map(p => p.value).join(''))
      assert(labels.includes(': [Int]') && labels.includes(', io'), labels.join(' | '))
    },
    async 'from a function to its proof'() {
      const file = path.join(path.dirname(uri.fsPath), 'proven.water')
      require('fs').writeFileSync(file, 'import std.proof\n\nfn low(n: Int) -> Int:\n  if n > 5 then 5 else n\n\n@proof(low)\ntest "at most five" (n: Int):\n  assert low(n) <= 5\n')
      const its = await vscode.workspace.openTextDocument(file)
      const lens = (await run('vscode.executeCodeLensProvider', its.uri)).find(l => l.command.command === 'water.goto')
      assert.equal(lens.range.start.line, 2)
      assert(lens.command.title.endsWith('test "at most five"'), lens.command.title)
      await run(lens.command.command, ...lens.command.arguments)
      assert.equal(vscode.window.activeTextEditor.selection.active.line, 6)
      require('fs').unlinkSync(file)
      editor = await vscode.window.showTextDocument(doc, vscode.ViewColumn.One)
    },
    async 'completion'() {
      await change('b.grow!(3)', 'b.grow!(b.)')
      const list = await run('vscode.executeCompletionItemProvider', uri, at('grow!(b.', 8), '.')
      const labels = list.items.map(i => i.label.label || i.label)
      await change('b.grow!(b.)', 'b.grow!(3)')
      assert(labels.includes('width') && labels.includes('area'), labels.join(' '))
    },
    async 'parameters of a call'() {
      const help = await run('vscode.executeSignatureHelpProvider', uri, at('grow!(', 6))
      assert(help.signatures[0].label.startsWith('fn grow'))
    },
    async 'references in both files, and rename'() {
      const refs = await run('vscode.executeReferenceProvider', uri, at('width: 2', 1))
      assert.equal(refs.length, 4)
      const edit = await run('vscode.executeDocumentRenameProvider', uri, at('width: 2', 1), 'wide')
      assert.equal(edit.entries().length, 2)
    },
    async 'outline'() {
      const all = await run('vscode.executeDocumentSymbolProvider', vscode.Uri.file(path.join(folder, 'shapes.water')))
        || []
      // Only open documents have one.
      const mine = await run('vscode.executeDocumentSymbolProvider', uri)
      assert(mine.some(s => s.name === 'main'), JSON.stringify(all))
    },
    async 'formatting'() {
      await change('let a = b.area()', 'let   a=b.area( )')
      await run('editor.action.formatDocument')
      assert(doc.getText().includes('  let a = b.area()\n'))
    },
    async 'the server comes back after a restart'() {
      await run('water.restart')
      await change('b.area()', 'b.aera()')
      await code('E101')
      await change('b.aera()', 'b.area()')
    },
    ...debug.tests(folder, vscode.workspace.getConfiguration('water').get('path'), until),
    ...profile
  }
  let bad = 0
  const only = process.env.WATER_ONLY || ''
  for (const [name, test] of Object.entries(tests)) {
    if (!name.includes(only)) continue
    try {
      await Promise.race([test(), new Promise((_, no) => setTimeout(no, 90000, new Error('took longer than 90 seconds')))])
      console.log(`ok ${name}`)
    } catch (error) {
      bad++
      console.log(`FAILED ${name}\n  ${error.message}`)
    }
  }
  if (bad) throw new Error(`${bad} failed`)
}
