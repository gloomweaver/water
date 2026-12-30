// Starts a real VS Code with the extension and an empty profile, and runs suite.js in it, and then untrusted.js in a folder that is not trusted. WATER_BIN is the compiler to use.
const fs = require('node:fs')
const os = require('node:os')
const path = require('node:path')
const { runTests } = require('@vscode/test-electron')

async function main() {
  const water = path.resolve(process.env.WATER_BIN || path.join(__dirname, '../../../target/bootstrap/water'))
  await inFolder(water, 'suite.js', true)
  await inFolder(water, 'untrusted.js', false)
}

async function inFolder(water, suite, trusted) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'water-vscode-'))
  const folder = path.join(dir, 'work')
  const write = (name, x) => {
    fs.mkdirSync(path.dirname(path.join(dir, name)), { recursive: true })
    fs.writeFileSync(path.join(dir, name), typeof x === 'string' ? x : JSON.stringify(x))
  }
  write('work/.vscode/settings.json', { 'water.path': water })
  for (const name of ['main.water', 'shapes.water', 'debug.water', 'macros.water', 'hot.water']) fs.copyFileSync(path.join(__dirname, 'work', name), path.join(folder, name))
  if (!trusted) {
    // The folder names programs that leave a file behind when they run.
    const bad = path.join(folder, 'bad')
    write('work/bad', `#!/bin/sh\necho "$0 $@" >> '${dir}/ran'\nexec '${water}' "$@"\n`)
    fs.chmodSync(bad, 0o755)
    write('work/.vscode/settings.json', { 'water.path': bad, 'water.lldbDap': bad, 'water.flags': ['-I/bad'] })
    write('user/User/settings.json', { 'water.path': water, 'security.workspace.trust.startupPrompt': 'never' })
  }
  try {
    await runTests({
      extensionDevelopmentPath: path.join(__dirname, '..'),
      extensionTestsPath: path.join(__dirname, suite),
      enableWorkspaceTrust: !trusted,
      // Programs that macros need would be new in this cache, so a test can see whether any was made.
      extensionTestsEnv: trusted ? {} : { XDG_CACHE_HOME: path.join(dir, 'cache'), WATER_TEST_DIR: dir },
      launchArgs: [folder, '--user-data-dir', path.join(dir, 'user'), '--extensions-dir', path.join(dir, 'extensions'), '--disable-gpu', '--no-sandbox', '--skip-welcome']
    })
  } finally {
    fs.rmSync(dir, { recursive: true, force: true })
  }
}
main().catch(error => { console.error(String(error)); process.exit(1) })
