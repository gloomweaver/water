// Debugging as a person does it: breakpoints in the editor, and the values that the Variables view gets.
const assert = require('node:assert')
const { execFileSync, spawn } = require('node:child_process')
const path = require('node:path')
const vscode = require('vscode')

exports.tests = (folder, water, until) => {
  const file = path.join(folder, 'debug.water')
  const uri = vscode.Uri.file(file)
  let stops = []
  let output = ''
  vscode.debug.registerDebugAdapterTrackerFactory('water', {
    createDebugAdapterTracker: () => ({
      onWillReceiveMessage(m) { if (process.env.WATER_LOG) console.log('> ' + JSON.stringify(m).slice(0, 400)) },
      onDidSendMessage(m) {
        if (process.env.WATER_LOG) console.log('< ' + JSON.stringify(m).slice(0, 400))
        if (m.type === 'event' && m.event === 'stopped') stops.push(m.body)
        if (m.type === 'event' && m.event === 'output') output += m.body.output
        if (m.type === 'response' && m.success === false) output += `[${m.command}: ${m.message}]\n`
      }
    })
  })
  const line = async text => (await vscode.workspace.openTextDocument(uri)).getText().split('\n').findIndex(l => l.includes(text))
  async function breakAt(text) {
    vscode.debug.removeBreakpoints(vscode.debug.breakpoints)
    if (text) vscode.debug.addBreakpoints([new vscode.SourceBreakpoint(new vscode.Location(uri, new vscode.Position(await line(text), 0)))])
  }
  const ask = (what, args) => vscode.debug.activeDebugSession.customRequest(what, args)
  async function stopped() {
    let s
    try {
      s = await until('a stop', () => stops.shift())
    } catch (error) {
      throw new Error(`${error.message}\n${output}`)
    }
    const { stackFrames } = await ask('stackTrace', { threadId: s.threadId })
    return { id: s.threadId, frames: stackFrames }
  }
  async function values(frame) {
    const { scopes } = await ask('scopes', { frameId: frame.id })
    const { variables } = await ask('variables', { variablesReference: scopes[0].variablesReference })
    return Object.fromEntries(variables.map(v => [v.name, v]))
  }
  const inside = async v => Object.fromEntries((await ask('variables', { variablesReference: v.variablesReference })).variables.map(x => [x.name, x.value]))
  async function session(config, work) {
    stops = []
    output = ''
    const ended = new Promise(done => { const x = vscode.debug.onDidTerminateDebugSession(() => { x.dispose(); done() }) })
    if (!await vscode.debug.startDebugging(vscode.workspace.workspaceFolders[0], { type: 'water', name: 'test', ...config })) throw new Error('it does not start')
    try {
      await work()
    } finally {
      await vscode.debug.stopDebugging()
      await ended
      await breakAt()
    }
  }
  // Where the program stops after a line of input, everything has a value.
  async function look() {
    const { frames, id } = await stopped()
    assert.equal(frames[0].name.replace(/\(.*/, ''), 'main')
    assert.equal(frames[0].line, await line('let p = grow') + 1)
    assert.equal(path.basename(frames[0].source.path), 'debug.water')
    const v = await values(frames[0])
    assert.equal(v.line.value, '"hi there"')
    assert.equal(v.words.value, '["hi", "there"]')
    assert.deepEqual(await inside(v.words), { '[0]': '"hi"', '[1]': '"there"' })
    assert.equal(v.seen.value, '{"hi": 2, "there": 5}')
    assert.deepEqual(await inside(v.seen), { '["hi"]': '2', '["there"]': '5' })
    assert.equal(v.first.value, '"hi"')
    assert.equal(v.words.type, '[Str]')
    assert(!v.p, 'p is not declared yet')
    return id
  }
  return {
    async 'debugging: launch, variables and steps'() {
      await breakAt('let p = grow')
      await session({ request: 'launch', program: file, args: ['hi there'] }, async () => {
        const threadId = await look()
        await ask('stepIn', { threadId })
        const { frames } = await stopped()
        assert.equal(frames[0].name.replace(/\(.*/, ''), 'grow')
        assert.equal(frames[0].line, await line('let bigger') + 1)
        const v = await values(frames[0])
        assert.equal(v.p.value, 'Point(x: 1, name: "a")')
        assert.deepEqual(await inside(v.p), { x: '1', name: '"a"' })
        assert.equal(v.by.value, '2')
        await ask('next', { threadId })
        const next = await stopped()
        assert.equal(next.frames[0].line, await line('  bigger') + 1)
        assert.equal((await values(next.frames[0])).bigger.value, 'Point(x: 3, name: "a!")')
      })
    },
    async 'debugging: a program that reads from a terminal'() {
      await breakAt('let p = grow')
      await session({ request: 'launch', program: file, runInTerminal: true }, async () => {
        const terminal = await until('the terminal', () => vscode.window.activeTerminal || vscode.window.terminals.at(-1))
        terminal.sendText('hi there')
        await look()
      })
    },
    async 'debugging: attach'() {
      const exe = path.join(folder, 'attached')
      execFileSync(water, ['build', '--debug', file, '-o', exe])
      // Linux lets only a parent debug its child, unless the child says otherwise.
      const child = process.platform === 'linux'
        ? spawn('python3', ['-c', 'import ctypes, os, sys\nctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0)\nos.execv(sys.argv[1], sys.argv[1:])', exe])
        : spawn(exe)
      try {
        child.stdin.write('one\n')
        await new Promise(done => child.stdout.once('data', done))
        await breakAt('let p = grow')
        await session({ request: 'attach', pid: child.pid }, async () => {
          await until('the breakpoint', () => vscode.debug.activeDebugSession)
          child.stdin.write('hi there\n')
          await look()
        })
      } finally {
        child.kill('SIGKILL')
      }
    },
    async 'debugging: one test, up to the line that fails'() {
      const lenses = await vscode.commands.executeCommand('vscode.executeCodeLensProvider', uri)
      const lens = lenses.find(l => l.command.title === 'Debug' && l.command.arguments[1] === 'fails')
      stops = []
      const ended = new Promise(done => { const x = vscode.debug.onDidTerminateDebugSession(() => { x.dispose(); done() }) })
      assert(await vscode.commands.executeCommand(lens.command.command, ...lens.command.arguments))
      const { frames, id } = await stopped()
      const at = frames.find(f => f.source && path.basename(f.source.path || '') === 'debug.water')
      assert(at, JSON.stringify(frames))
      assert.equal(at.line, await line('xs.len() == 3') + 1)
      assert.equal((await values(at)).xs.value, '[1, 2]')
      await ask('continue', { threadId: id })
      await ended
      assert(output.includes('FAIL  fails') && !output.includes('grows'), output)
    }
  }
}
