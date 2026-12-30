// Runs inside VS Code. It asks the editor, not the server, so it sees what a person would see.
const assert = require('node:assert')
const path = require('node:path')
const vscode = require('vscode')
const debug = require('./debug')

const run = (command, ...args) => vscode.commands.executeCommand(command, ...args)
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
  const editor = await vscode.window.showTextDocument(doc)
  const at = (text, add = 0) => {
    const i = doc.getText().indexOf(text)
    assert(i >= 0, `no ${text}`)
    return doc.positionAt(i + add)
  }
  const errors = () => vscode.languages.getDiagnostics(uri)
  const code = wanted => until(wanted, () => errors().find(d => d.code === wanted))
  const change = (from, to) => editor.edit(e => e.replace(new vscode.Range(at(from), at(from, from.length)), to))
  const tests = {
    async 'the language is known'() {
      assert.equal(doc.languageId, 'water')
    },
    async 'warnings, and a repair'() {
      const d = await code('W003')
      const actions = await run('vscode.executeCodeActionProvider', uri, d.range)
      const fix = actions.find(a => a.title.includes('let'))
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
    async 'type hints and passed capabilities'() {
      const hints = await run('vscode.executeInlayHintProvider', uri, new vscode.Range(0, 0, doc.lineCount, 0))
      const labels = hints.map(h => typeof h.label === 'string' ? h.label : h.label.map(p => p.value).join(''))
      assert(labels.includes(': [Int]') && labels.includes(', io'), labels.join(' | '))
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
    ...debug.tests(folder, vscode.workspace.getConfiguration('water').get('path'), until)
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
