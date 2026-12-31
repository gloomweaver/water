// F5: builds with `water build --debug` and starts LLDB's own debug adapter, `lldb-dap`, on the result.
const { execFile, execFileSync } = require('node:child_process')
const crypto = require('node:crypto')
const fs = require('node:fs')
const path = require('node:path')
const vscode = require('vscode')
const { Adapter } = require('./adapter')
const handrails = require('./handrails')

const settings = () => vscode.workspace.getConfiguration('water')
// VS Code asks before it debugs or runs a task in a folder that is not trusted. This is for the case that it does not.
function needsTrust() {
  if (!vscode.workspace.isTrusted) throw new Error('Water runs and debugs programs only in folders that you trust.')
}
const isFile = p => { try { return fs.statSync(p).isFile() } catch { return false } }

function run(command, args, options) {
  return new Promise(done => execFile(command, args, { maxBuffer: 1 << 26, ...options }, (error, stdout, stderr) =>
    done({ error, stdout, text: (stderr + stdout).trim() || (error ? String(error.message) : '') })))
}

// Debian and Ubuntu put the version behind the name. The newest one wins.
function adapter() {
  const own = settings().get('lldbDap')
  if (own) return isFile(own) ? own : undefined
  const found = []
  const dirs = (process.env.PATH || '').split(':').filter(Boolean)
  for (const dir of [...dirs, '/usr/bin', '/opt/homebrew/opt/llvm/bin', '/home/linuxbrew/.linuxbrew/opt/llvm/bin']) {
    let names = []
    try { names = fs.readdirSync(dir) } catch {}
    if (names.includes('lldb-dap')) return path.join(dir, 'lldb-dap')
    for (const name of names) {
      const m = /^lldb-dap-(\d+)$/.exec(name)
      if (m) found.push([Number(m[1]), path.join(dir, name)])
    }
  }
  if (found.length) return found.sort((a, b) => b[0] - a[0])[0][1]
  if (process.platform !== 'darwin') return undefined
  // Apple's tools have it, but not in PATH.
  try {
    return execFileSync('xcrun', ['-f', 'lldb-dap'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim() || undefined
  } catch {
    return undefined
  }
}
const missing = () => settings().get('lldbDap')
  ? `There is no \`${settings().get('lldbDap')}\`, which the setting water.lldbDap names.`
  : 'Debugging needs `lldb-dap`, which comes with LLDB. ' + (process.platform === 'darwin'
    ? 'Install Apple\'s command line tools with `xcode-select --install`.'
    : 'Install it with your package manager, on Ubuntu and Debian with `sudo apt install lldb`.')

async function failed(message, output) {
  if (output) {
    output.error(message)
    output.show(true)
    vscode.window.showErrorMessage('The program could not be built for debugging. The output of Water says why.')
  } else vscode.window.showErrorMessage(message)
}

// The folder of `project.water` around a file, if there is one
function project(file) {
  for (let dir = path.dirname(file); ; dir = path.dirname(dir)) {
    if (isFile(path.join(dir, 'project.water'))) return dir
    if (dir === path.dirname(dir)) return undefined
  }
}

class Configurations {
  constructor(compiler, output, storage) { Object.assign(this, { compiler, output, storage }) }

  provideDebugConfigurations() {
    return [{ type: 'water', request: 'launch', name: 'Debug this Water file', program: '${file}' }]
  }

  // Without a launch.json there is nothing in `config`.
  resolveDebugConfiguration(folder, config) {
    if (config.type || config.request) return config
    const doc = vscode.window.activeTextEditor?.document
    if (doc?.languageId !== 'water') return undefined
    const start = { type: 'water', request: 'launch', name: 'Water', program: doc.fileName }
    // A file without `main` belongs to a program that `project.water` names.
    if (!/^fn main\b/m.test(doc.getText()) && project(doc.fileName)) start.program = project(doc.fileName)
    return start
  }

  async resolveDebugConfigurationWithSubstitutedVariables(folder, config) {
    needsTrust()
    if (!vscode.workspace.isTrusted) return failed('Debugging runs the program, so it needs a workspace that you trust.')
    if (!adapter()) return failed(missing())
    const water = this.compiler()
    // The script fits the compiler that made the program, so the compiler has it.
    const script = await run(water, ['lldb'])
    if (script.error) return failed(`\`${water}\` cannot make programs for a debugger. Debugging needs a newer compiler.`)
    const out = { ...config }
    out.initCommands = [`command script import "${script.stdout.trim()}"`, ...config.initCommands || []]
    out.preRunCommands = [...config.stopAtPanic === false ? [] : ['breakpoint set --name rt_fail', 'breakpoint command add -F water_lldb.panicked'], ...config.preRunCommands || []]
    for (const key of ['stopAtPanic', 'test', 'live', 'flags']) delete out[key]
    if (config.request === 'attach') {
      if (!config.pid && !config.program) return failed('Say with `pid` which program to attach to.')
      if (config.pid) out.pid = Number(config.pid)
      return out
    }
    if (!config.program) return failed('Say with `program` which file to debug.')
    const exe = await this.build(water, config)
    if (!exe) return undefined
    // VS Code restarts with the result of this function, and the file may have changed by then.
    out.from = { ...config }
    this.built = exe
    out.program = exe
    out.cwd = config.cwd || folder?.uri.fsPath || path.dirname(config.program)
    out.args = config.test ? [].concat(config.test === true ? [] : config.test) : config.args || []
    if (config.env && !Array.isArray(config.env)) out.env = Object.entries(config.env).map(([k, v]) => `${k}=${v}`)
    return out
  }

  async build(water, config) {
    const dir = path.join(this.storage, 'debug')
    fs.mkdirSync(dir, { recursive: true })
    // One place for each program, so that they do not pile up.
    const name = path.basename(config.program, '.water').replace(/[^\w.-]/g, '_')
    const exe = path.join(dir, name + '-' + crypto.createHash('sha256').update(config.program + (config.test ? ' test' : '') + (config.live ? ' live' : '')).digest('hex').slice(0, 8))
    const whole = !config.program.endsWith('.water')
    const args = ['build', '--debug', ...config.test ? ['--test'] : [], ...config.live ? ['--live'] : [], ...handrails.flags(config.flags)]
    if (!whole) args.push(config.program)
    args.push('-o', exe)
    const cwd = whole ? config.program : path.dirname(config.program)
    const made = await vscode.window.withProgress({ location: vscode.ProgressLocation.Window, title: 'Building for debugging' },
      () => run(water, args, { cwd, env: { ...process.env, PWD: cwd } }))
    if (!made.error) return exe
    await failed(made.text, this.output)
  }
}

async function pick() {
  const { stdout } = await run('ps', ['-axo', 'pid=,args='])
  const items = stdout.split('\n').map(l => /^\s*(\d+)\s+(.*)$/.exec(l)).filter(Boolean)
    .map(m => ({ label: path.basename(m[2].split(' ')[0]), description: m[1], detail: m[2] })).reverse()
  return (await vscode.window.showQuickPick(items, { placeHolder: 'The program to attach to', matchOnDescription: true, matchOnDetail: true }))?.description
}

// "Run" and "Debug" above `fn main` and each test, and "Profile" above `fn main`
const lenses = {
  provideCodeLenses(doc) {
    if (!settings().get('codeLens') || !vscode.workspace.isTrusted) return []
    const out = []
    for (let i = 0; i < doc.lineCount; i++) {
      const line = doc.lineAt(i).text
      const test = /^test ("(?:[^"\\]|\\.)*")/.exec(line)
      if (!test && !/^fn main\b/.test(line)) continue
      let name
      try { name = test && JSON.parse(test[1]) } catch { continue }
      // Whoever starts such a test by itself wants it to run.
      const live = !!test && /^\s*\(.*\bcap /.test(line.slice(test[0].length))
      const range = new vscode.Range(i, 0, i, line.length)
      out.push(new vscode.CodeLens(range, { title: 'Run', command: 'water.run', arguments: [doc.uri, name || undefined, live] }))
      out.push(new vscode.CodeLens(range, { title: 'Debug', command: 'water.debug', arguments: [doc.uri, name || undefined, live] }))
      if (!test) out.push(new vscode.CodeLens(range, { title: 'Profile', command: 'water.profile', arguments: [doc.uri] }))
    }
    return out
  }
}

exports.register = (context, compiler, output, complete) => {
  const configurations = new Configurations(compiler, output, context.globalStorageUri.fsPath)
  const folderOf = uri => vscode.workspace.getWorkspaceFolder(uri)
  context.subscriptions.push(
    vscode.debug.registerDebugConfigurationProvider('water', configurations),
    vscode.debug.registerDebugAdapterDescriptorFactory('water', {
      async createDebugAdapterDescriptor({ configuration }) {
        needsTrust()
        const path = adapter()
        if (!path) throw new Error(missing())
        if (configuration.from && configurations.built !== configuration.program && !await configurations.build(compiler(), configuration.from)) throw new Error('The program could not be built.')
        configurations.built = undefined
        return new vscode.DebugAdapterInlineImplementation(new Adapter(path, complete))
      }
    }),
    vscode.languages.registerCodeLensProvider({ scheme: 'file', language: 'water' }, lenses),
    vscode.commands.registerCommand('water.pickProcess', pick),
    vscode.commands.registerCommand('water.debug', (uri, test, live) => vscode.debug.startDebugging(folderOf(uri),
      { type: 'water', request: 'launch', name: test || path.basename(uri.fsPath), program: uri.fsPath, ...test ? { test, live } : {} })),
    vscode.commands.registerCommand('water.run', async (uri, test, live) => {
      needsTrust()
      await vscode.workspace.save(uri)
      const flags = handrails.flags()
      const what = new vscode.ProcessExecution(compiler(), [test ? 'test' : 'run', ...live ? ['--live'] : [], ...flags, uri.fsPath, ...test ? [test] : []], { cwd: folderOf(uri)?.uri.fsPath || path.dirname(uri.fsPath) })
      const task = new vscode.Task({ type: 'process' }, vscode.TaskScope.Workspace, test || path.basename(uri.fsPath), 'water', what)
      task.presentationOptions = { clear: true, showReuseMessage: false }
      return vscode.tasks.executeTask(task)
    })
  )
}
