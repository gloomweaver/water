// Debugging as a person does it: breakpoints in the editor, and the values that the Variables view gets.
const assert = require('node:assert')
const { execFileSync, spawn } = require('node:child_process')
const fs = require('node:fs')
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
  async function breakAt(text, condition, hits, message) {
    vscode.debug.removeBreakpoints(vscode.debug.breakpoints)
    if (text) vscode.debug.addBreakpoints([new vscode.SourceBreakpoint(new vscode.Location(uri, new vscode.Position(await line(text), 0)), true, condition, hits, message)])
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
    return { id: s.threadId, frames: stackFrames, reason: s.reason }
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
  // Linux lets only a parent debug its child, unless the child says otherwise.
  const start = exe => {
    execFileSync(water, ['build', '--debug', file, '-o', exe])
    if (process.platform !== 'linux') return spawn(exe)
    const allow = 'import ctypes, os, sys\nctypes.CDLL(None).prctl(0x59616d61, ctypes.c_ulong(-1), 0, 0, 0)\nos.execv(sys.argv[1], sys.argv[1:])'
    return spawn('python3', ['-c', allow, exe])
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
    async 'debugging: conditions, expressions and messages are Water'() {
      const args = ['one', 'x yy', 'a bb ccc'] // the last one comes first
      await breakAt('seen.set!', 'w.len() > 1 and words.any(x => x == "ccc")')
      await session({ request: 'launch', program: file, args }, async () => {
        const { frames, id } = await stopped()
        const frameId = frames[0].id
        assert.equal((await values(frames[0])).w.value, '"bb"')
        const value = async (expression, context) => ask('evaluate', { expression, frameId, context })
        for (const context of ['watch', 'hover', 'repl']) assert.equal((await value('words.map(x => x.len())', context)).result, '[1, 2, 3]')
        assert.equal((await value('grow(Point(x: 1, name: "q"), 5)', 'watch')).result, 'Point(x: 6, name: "q!")')
        const list = await value('words', 'watch')
        assert.deepEqual(await inside(list), { '[0]': '"a"', '[1]': '"bb"', '[2]': '"ccc"' })
        await assert.rejects(value('words.lem()', 'watch'), /`lem`/)
        await assert.rejects(value('words[9]', 'watch'), /index 9 is out of range/)
        await assert.rejects(value('io.print("x")', 'repl'), /has none/)
        assert((await value('`breakpoint list', 'repl')).result.includes('Current breakpoints'))
        const { scopes } = await ask('scopes', { frameId })
        assert.deepEqual(scopes.slice(0, 2).map(s => s.name), ['Locals', 'Capabilities'])
        assert.deepEqual(await inside(scopes[1]), { io: 'Stdio', env: 'Env' })
        const own = await values(frames[0])
        assert(own.words && !own.io && !own.env, 'a capability among the variables')
        assert.equal((await value('io', 'hover')).result, 'Stdio')
        const offered = async text => (await ask('completions', { frameId, text, column: text.length + 1 })).targets.map(t => t.label)
        const names = await offered('wo')
        assert(names.includes('words') && names.includes('grow') && !names.includes('io') && !names.includes('p'), String(names))
        assert((await offered('words.len() > 1 and words.')).includes('filter'))
        assert((await offered('grow(Point(x: 1, name: "é"), 2).')).includes('name'))
        // As VS Code asks for the condition of a breakpoint
        const { items } = await vscode.commands.executeCommand('vscode.executeCompletionItemProvider', uri, new vscode.Position(await line('seen.set!'), 0))
        assert(items.some(i => i.label === 'words.len') && !items.some(i => i.label === 'io'), 'no paths')
        // While it runs, a condition can change.
        await breakAt('seen.set!', 'w == "yy"')
        await new Promise(done => setTimeout(done, 500))
        await ask('continue', { threadId: id })
        assert.equal((await values((await stopped()).frames[0])).w.value, '"yy"')
      })
      await breakAt('seen.set!', 'w.size() > 1')
      await session({ request: 'launch', program: file, args }, async () => {
        const { id, reason } = await stopped()
        assert.equal(reason, 'exception')
        const why = await ask('exceptionInfo', { threadId: id })
        assert(why.description.includes('w.size() > 1') && why.description.includes('`size`'), why.description)
      })
      await breakAt('seen.set!', undefined, '3')
      await session({ request: 'launch', program: file, args }, async () => {
        assert.equal((await values((await stopped()).frames[0])).w.value, '"ccc"')
      })
      await breakAt('seen.set!', 'w != "a"', undefined, 'saw "{w}" of {words.len()}')
      await session({ request: 'launch', program: file, args }, async () => {
        await until('the messages', () => output.includes('saw "one" of 1'))
        assert(output.includes('saw "ccc" of 3') && !output.includes('saw "a"'), output)
        assert.equal(stops.length, 0)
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
      const child = start(exe)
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
    async 'debugging: attach, pause, and leave the program running'() {
      const exe = path.join(folder, 'attached')
      const child = start(exe)
      try {
        child.stdin.write('one\n')
        await new Promise(done => child.stdout.once('data', done))
        await session({ request: 'attach', pid: child.pid }, async () => {
          await until('the session', async () => vscode.debug.activeDebugSession && (await ask('threads')).threads.length)
          await ask('pause', { threadId: child.pid })
          const { frames, reason } = await stopped()
          if (process.platform === 'linux') assert.equal(reason, 'pause')
          assert(frames.every(f => !f.source || fs.existsSync(f.source.path)), 'sources that are not here')
          await vscode.commands.executeCommand('workbench.action.debug.disconnect')
          await until('the end', () => !vscode.debug.activeDebugSession)
        })
        child.stdin.write('two\n')
        await new Promise(done => child.stdout.once('data', done))
      } finally {
        child.kill('SIGKILL')
      }
    },
    async 'debugging: a restart runs the changed program'() {
      const changed = path.join(folder, 'changed.water')
      const write = text => fs.writeFileSync(changed, `fn main(io: cap Stdio):\n  io.print("${text}")\n  io.read_line()\n`)
      write('before')
      await session({ request: 'launch', program: changed, runInTerminal: false }, async () => {
        await until('the first output', () => output.includes('before'))
        write('after')
        await vscode.commands.executeCommand('workbench.action.debug.restart')
        await until('the new output', () => output.includes('after'))
      })
    },
    async 'debugging: one test, up to the line that fails'() {
      const lenses = await vscode.commands.executeCommand('vscode.executeCodeLensProvider', uri)
      const lens = lenses.find(l => l.command.title === 'Debug' && l.command.arguments[1] === 'fails')
      stops = []
      const ended = new Promise(done => { const x = vscode.debug.onDidTerminateDebugSession(() => { x.dispose(); done() }) })
      assert(await vscode.commands.executeCommand(lens.command.command, ...lens.command.arguments))
      const { frames, id, reason } = await stopped()
      // What VS Code opens is the first frame with a source.
      const at = frames.find(f => f.source)
      assert.equal(path.basename(at.source.path), 'debug.water')
      assert.equal(reason, 'exception')
      const why = await ask('exceptionInfo', { threadId: id })
      assert.equal(why.description, 'assertion failed: 2 == 3')
      assert.equal(at.line, await line('xs.len() == 3') + 1)
      assert.equal((await values(at)).xs.value, '[1, 2]')
      await ask('continue', { threadId: id })
      await ended
      assert(output.includes('FAIL  fails') && !output.includes('grows'), output)
    }
  }
}
