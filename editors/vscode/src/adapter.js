// Stands between VS Code and `lldb-dap`, and changes what only makes sense for C: a panic becomes an exception at its line, code without
// a source stays closed, and there are no switches for exceptions of C++. Expressions are Water, which `water_lldb.py` evaluates.
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const vscode = require('vscode')

const OWN = 1 << 30 // numbers of requests that VS Code does not know of
const CAPABILITIES = 2 ** 30 // from this number on, groups of capabilities
const MARK = 'water-answer: '

class Adapter {
  // `complete` asks the language server.
  constructor(path, complete) {
    this.complete = complete
    this.places = new Map() // of the frames
    this.heard = new vscode.EventEmitter()
    this.onDidSendMessage = this.heard.event
    this.waiting = new Map()
    this.panics = new Map()
    this.capabilities = []
    this.ruled = new Set() // the breakpoints with a condition or a message
    this.files = new Map()
    this.next = OWN
    this.rest = Buffer.alloc(0)
    // Otherwise LLDB may first look for the debug info of the C library on the network, for a minute or more.
    this.process = spawn(path, [], { env: { ...process.env, DEBUGINFOD_URLS: '' }, stdio: ['pipe', 'pipe', 'ignore'] })
    this.process.stdout.on('data', data => this.read(data))
    this.process.stdin.on('error', () => {})
    this.process.on('error', error => this.end(error.message))
    this.process.on('exit', () => this.end())
  }

  end(why) {
    if (this.ended) return
    this.ended = true
    for (const done of this.waiting.values()) done(undefined)
    this.waiting.clear()
    if (why) this.heard.fire({ type: 'event', seq: 0, event: 'output', body: { category: 'stderr', output: why + '\n' } })
    this.heard.fire({ type: 'event', seq: 0, event: 'terminated' })
  }

  dispose() {
    // LLDB ends the program too, unless it was attached to it.
    this.process.stdin.end()
    setTimeout(() => this.process.kill(), 2000).unref()
  }

  read(data) {
    this.rest = Buffer.concat([this.rest, data])
    for (;;) {
      const head = this.rest.indexOf('\r\n\r\n')
      if (head < 0) return
      const size = Number(/Content-Length: *(\d+)/i.exec(this.rest.toString('latin1', 0, head))?.[1])
      if (this.rest.length < head + 4 + size) return
      const message = JSON.parse(this.rest.toString('utf8', head + 4, head + 4 + size))
      this.rest = this.rest.subarray(head + 4 + size)
      this.fromLldb(message)
    }
  }

  write(message) {
    const text = JSON.stringify(message)
    if (!this.ended) this.process.stdin.write(`Content-Length: ${Buffer.byteLength(text)}\r\n\r\n${text}`)
  }

  // The answer's body, or undefined if there is none
  ask(command, args) {
    const seq = this.next++
    return new Promise(done => {
      if (this.ended) return done(undefined)
      this.waiting.set(seq, done)
      this.write({ type: 'request', seq, command, arguments: args })
    })
  }

  // What a function of `water_lldb.py` returns, or undefined if there is no answer
  async script(call, frameId) {
    const answer = await this.ask('evaluate', { expression: `\`script import json; print("${MARK}" + json.dumps(water_lldb.${call}))`, frameId, context: 'repl' })
    // Older versions repeat the question in front of the answer.
    try { return JSON.parse(answer.result.split(MARK).pop()) } catch { return undefined }
  }

  question(what, frameId) {
    return this.script(`answer("${Buffer.from(JSON.stringify(what)).toString('hex')}")`, frameId)
  }

  respond(message, body, error) {
    this.heard.fire({ type: 'response', seq: 0, request_seq: message.seq, command: message.command, success: !error, body, ...error ? { message: error } : {} })
  }

  // In the console, a backtick before the text makes it a command for LLDB.
  async evaluate(message) {
    const { expression, frameId, context } = message.arguments
    if (frameId === undefined || expression.startsWith('`')) return this.write(message)
    const answer = await this.question({ text: expression }, frameId)
    if (!answer || answer.foreign || answer.variable) {
      // For the console, LLDB would first look for a command with this name.
      return this.write({ ...message, arguments: { ...message.arguments, context: context === 'repl' ? 'watch' : context } })
    }
    if (answer.error) return this.respond(message, undefined, answer.error)
    this.respond(message, { result: answer.value, variablesReference: 0 })
  }

  async completions(message) {
    const { frameId, text, column, line = 1 } = message.arguments
    const at = this.places.get(frameId)
    if (!at || text.startsWith('`')) return this.write(message)
    const lines = text.split('\n')
    const before = [...lines.slice(0, line - 1), lines[line - 1].slice(0, column - 1)].join(' ')
    const found = await this.complete(vscode.Uri.file(at.path), at.line - 1, before, false).catch(() => [])
    const length = /[A-Za-z0-9_]*$/.exec(before)[0].length
    const types = { 2: 'method', 3: 'function', 5: 'field', 6: 'variable', 7: 'class', 9: 'module', 14: 'keyword', 21: 'value', 22: 'class', 25: 'class' }
    this.respond(message, { targets: found.map(x => ({ label: x.label, detail: x.detail, sortText: x.sortText, type: types[x.kind], length })) })
  }

  // LLDB gets breakpoints without what only Water can decide. Until the script knows of it, their condition is never true.
  async breakpoints(message) {
    const asked = message.arguments.breakpoints || []
    const hits = b => /^\s*\d+\s*$/.test(b.hitCondition || '') ? Number(b.hitCondition) : 0
    const rule = b => !!(b.condition || b.logMessage || b.hitCondition)
    const plain = asked.map(b => {
      const { condition, logMessage, hitCondition, ...rest } = b
      return rule(b) ? { ...rest, condition: '0' } : rest
    })
    const body = await this.ask(message.command, { ...message.arguments, breakpoints: plain })
    if (!body) return this.respond(message, undefined, 'LLDB did not take the breakpoints.')
    const known = body.breakpoints.map((b, i) => [b, asked[i]]).filter(([b, a]) => a && b.id !== undefined && (rule(a) || this.ruled.has(b.id)))
    if (known.length) {
      const wrong = await this.question({ rules: known.map(([b, a]) => [b.id, a.condition || '', a.logMessage || '', hits(a)]) }) || []
      known.forEach(([b, a], i) => {
        if (rule(a)) this.ruled.add(b.id)
        else this.ruled.delete(b.id)
        const why = wrong[i] || (a.hitCondition && !hits(a) ? 'A hit count is a whole number.' : '')
        if (why) Object.assign(b, { verified: false, message: why })
      })
    }
    this.respond(message, body)
  }

  // The capabilities of a function are a group of their own.
  async scopes(message) {
    const { frameId } = message.arguments
    const body = await this.ask('scopes', message.arguments)
    if (!body) return this.respond(message, undefined, 'There are no variables here.')
    const known = await this.question({ capabilities: true }, frameId)
    const at = body.scopes.findIndex(s => s.name === 'Locals')
    this.locals = body.scopes[at]?.variablesReference
    if (known?.length) {
      const variablesReference = CAPABILITIES + this.capabilities.push(known) - 1
      body.scopes.splice(at + 1, 0, { name: 'Capabilities', variablesReference, namedVariables: known.length, expensive: false })
    }
    this.respond(message, body)
  }

  async variables(message) {
    const reference = message.arguments.variablesReference
    const group = this.capabilities[reference - CAPABILITIES]
    if (group) return this.respond(message, { variables: group.map(([name, value]) => ({ name, value, evaluateName: name, variablesReference: 0 })) })
    if (reference !== this.locals) return this.write(message)
    const body = await this.ask('variables', message.arguments)
    if (!body) return this.respond(message, undefined, 'The variables cannot be read.')
    this.respond(message, { ...body, variables: body.variables.filter(v => !/^(cap|limited) /.test(v.type || '')) })
  }

  handleMessage(message) {
    const why = message.command === 'exceptionInfo' && this.panics.get(message.arguments.threadId)
    if (why) {
      return this.respond(message, { exceptionId: why.kind, description: why.text, breakMode: 'always' })
    }
    if (message.command === 'scopes') return this.scopes(message)
    if (message.command === 'variables') return this.variables(message)
    if (message.command === 'completions') return this.completions(message)
    if (message.command === 'evaluate') return this.evaluate(message)
    if (/^set(Function)?Breakpoints$/.test(message.command)) return this.breakpoints(message)
    if (message.command === 'pause') this.pause(message.arguments)
    else if (/^(continue|next|step|disconnect|terminate)/.test(message.command)) this.pausing = false
    this.write(message)
  }

  // LLDB forgets a pause that comes while the program is only about to go on, for example just after attaching.
  async pause(args) {
    this.pausing = true
    for (let i = 0; i < 10; i++) {
      await new Promise(done => setTimeout(done, 300))
      if (!this.pausing || this.ended) return
      await this.ask('pause', args)
    }
    this.pausing = false
  }

  fromLldb(message) {
    if (message.type === 'response' && message.request_seq >= OWN) {
      const done = this.waiting.get(message.request_seq)
      this.waiting.delete(message.request_seq)
      return done?.(message.success ? message.body : undefined)
    }
    if (message.type === 'event' && message.event === 'stopped') {
      this.panics.clear()
      this.capabilities = []
      this.places.clear()
      return this.stopped(message)
    }
    // LLDB would restart the old program. Without its help, VS Code starts anew, which builds.
    const able = message.command === 'initialize' ? message.body : message.event === 'capabilities' ? message.body.capabilities : undefined
    if (able) Object.assign(able, { exceptionBreakpointFilters: [], supportsRestartRequest: false, completionTriggerCharacters: ['.'] })
    // The console repeats what `stopped` asks for, and older versions repeat the question too, also in the answer.
    if (message.event === 'output' && message.body.output.includes(MARK)) return
    // LLDB offers assembly as a source, and files of the C library that are not on this computer.
    if (message.type === 'response' && message.command === 'stackTrace') for (const f of message.body?.stackFrames || []) if (f.source && !this.here(f.source)) delete f.source
    if (message.type === 'response' && message.command === 'stackTrace') {
      for (const f of message.body?.stackFrames || []) if (f.source?.path?.endsWith('.water')) this.places.set(f.id, { path: f.source.path, line: f.line })
    }
    // The program may have ended since the question.
    if (message.command === 'threads' && message.success === false) Object.assign(message, { success: true, message: undefined, body: { threads: [] } })
    this.heard.fire(message)
  }

  here(source) {
    if (source.sourceReference || !source.path) return false
    if (!this.files.has(source.path)) this.files.set(source.path, fs.existsSync(source.path))
    return this.files.get(source.path)
  }

  async stopped(message) {
    const threadId = message.body.threadId
    if (this.pausing) {
      this.pausing = false
      // On Linux, LLDB calls the signal with which it stops a program an exception.
      if (message.body.reason === 'exception') message.body = { ...message.body, reason: 'pause', description: 'Paused', text: undefined }
    }
    if (message.body.reason === 'breakpoint') {
      const top = await this.ask('stackTrace', { threadId, startFrame: 0, levels: 1 })
      const frame = top?.stackFrames[0]
      if (/^rt_fail\b/.test(frame?.name)) {
        const text = await this.script('why', frame.id) || 'panic'
        this.panics.set(threadId, { kind: 'panic', text })
        message.body = { ...message.body, reason: 'exception', description: 'Panic', text }
      } else if (this.ruled.size) {
        const text = await this.question({ trouble: true }, frame?.id)
        if (text) {
          this.panics.set(threadId, { kind: 'This breakpoint cannot decide whether to stop', text })
          message.body = { ...message.body, reason: 'exception', description: 'Breakpoint', text }
        }
      }
    }
    this.heard.fire(message)
  }
}
exports.Adapter = Adapter
