// Starts a real VS Code with the extension and an empty profile, and runs suite.js in it. WATER_BIN is the compiler to use.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { runTests } = require('@vscode/test-electron')

async function main() {
  const water = path.resolve(process.env.WATER_BIN || path.join(__dirname, '../../../target/bootstrap/water'))
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'water-vscode-'))
  const folder = path.join(dir, 'work')
  fs.mkdirSync(path.join(folder, '.vscode'), { recursive: true })
  for (const name of ['main.water', 'shapes.water', 'debug.water', 'macros.water']) fs.copyFileSync(path.join(__dirname, 'work', name), path.join(folder, name))
  fs.writeFileSync(path.join(folder, '.vscode/settings.json'), JSON.stringify({ 'water.path': water }))
  try {
    await runTests({
      extensionDevelopmentPath: path.join(__dirname, '..'),
      extensionTestsPath: path.join(__dirname, 'suite.js'),
      launchArgs: [folder, '--user-data-dir', path.join(dir, 'user'), '--extensions-dir', path.join(dir, 'extensions'), '--disable-workspace-trust', '--disable-gpu', '--no-sandbox', '--skip-welcome']
    })
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
}
main().catch(error => { console.error(String(error)); process.exit(1) })
