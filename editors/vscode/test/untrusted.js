// Runs inside VS Code, in a folder that nobody trusts. Its settings name programs that must not run, and one file has a macro.
const assert = require('node:assert')
const fs = require('node:fs')
const path = require('node:path')
const vscode = require('vscode')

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
  const dir = process.env.WATER_TEST_DIR
  const folder = vscode.workspace.workspaceFolders[0].uri.fsPath
  const open = async name => {
    const doc = await vscode.workspace.openTextDocument(path.join(folder, name))
    await vscode.window.showTextDocument(doc)
    return doc
  }
  const problems = doc => vscode.languages.getDiagnostics(doc.uri)
  const tests = {
    async 'the folder is not trusted'() {
      assert.equal(vscode.workspace.isTrusted, false)
    },
    async 'errors, formatting and definitions work without macros'() {
      const doc = await open('main.water')
      await until('a warning', () => problems(doc).find(d => d.code === 'W003'))
      const at = doc.positionAt(doc.getText().indexOf('grow') + 1)
      const [to] = await run('vscode.executeDefinitionProvider', doc.uri, at)
      assert.equal(path.basename((to.uri || to.targetUri).fsPath), 'shapes.water')
      await vscode.window.activeTextEditor.edit(e => e.insert(new vscode.Position(0, 0), 'const   N=1\n'))
      // VS Code drops this command if it still has to do with the change before it.
      await until('the formatted text', async () => {
        await run('editor.action.formatDocument')
        return doc.getText().startsWith('const N = 1\n')
      })
    },
    async 'a macro does not run, and a note says so'() {
      const doc = await open('macros.water')
      const d = await until('the note', () => problems(doc)[0])
      assert.equal(problems(doc).length, 1)
      assert.equal(d.severity, vscode.DiagnosticSeverity.Information)
      assert(d.message.includes('not trusted'), d.message)
      const cache = path.join(dir, 'cache/water')
      const made = fs.existsSync(cache) ? fs.readdirSync(cache).filter(x => /^(ct|rt|run|build)-/.test(x)) : []
      assert.deepEqual(made, [])
    },
    async 'nothing offers to run or debug'() {
      const doc = await open('main.water')
      assert.deepEqual(await run('vscode.executeCodeLensProvider', doc.uri), [])
      await assert.rejects(async () => run('water.run', doc.uri), /trust/)
    },
    async 'settings of the folder name no programs'() {
      assert.equal(vscode.workspace.getConfiguration('water').get('path').endsWith('/bad'), false)
      assert.equal(vscode.workspace.getConfiguration('water').get('lldbDap'), '')
      await run('water.restart')
      assert.equal(fs.existsSync(path.join(dir, 'ran')), false)
    }
  }
  let failed = 0
  for (const [name, test] of Object.entries(tests)) {
    try {
      await test()
      console.log(`ok untrusted: ${name}`)
    } catch (error) {
      failed++
      console.log(`FAILED untrusted: ${name}\n  ${error.stack || error}`)
    }
  }
  if (failed) throw new Error(`${failed} failed`)
}
