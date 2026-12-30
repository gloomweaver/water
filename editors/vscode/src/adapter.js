// Stands between VS Code and `lldb-dap`, and changes what only makes sense for C: a panic becomes an exception at its line, code without
// a source stays closed, and there are no switches for exceptions of C++.
const { spawn } = require('node:child_process')
const fs = require('node:fs')
const vscode = require('vscode')

const OWN = 1 << 30 // numbers of requests that VS Code does not know of
const MARK = 'water-panic: '

class Adapter {
  constructor(path) {
    this.heard = new vscode.EventEmitter()
    this.onDidSendMessage = this.heard.event
    this.waiting = new Map()
    this.panics = new Map()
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

  handleMessage(message) {
    const why = message.command === 'exceptionInfo' && this.panics.get(message.arguments.threadId)
    if (why) {
      const body = { exceptionId: 'panic', description: why, breakMode: 'always' }
      return this.heard.fire({ type: 'response', seq: 0, request_seq: message.seq, command: message.command, success: true, body })
    }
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
      return this.stopped(message)
    }
    // LLDB would restart the old program. Without its help, VS Code starts anew, which builds.
    const able = message.command === 'initialize' ? message.body : message.event === 'capabilities' ? message.body.capabilities : undefined
    if (able) Object.assign(able, { exceptionBreakpointFilters: [], supportsRestartRequest: false })
    // The console repeats what `stopped` asks for, and older versions repeat the question too, also in the answer.
    if (message.event === 'output' && message.body.output.includes(MARK)) return
    // LLDB offers assembly as a source, and files of the C library that are not on this computer.
    if (message.type === 'response' && message.command === 'stackTrace') for (const f of message.body?.stackFrames || []) if (f.source && !this.here(f.source)) delete f.source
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
        const answer = await this.ask('evaluate', { expression: `\`script print("${MARK}" + water_lldb.why)`, frameId: frame.id, context: 'repl' })
        const why = answer?.result.split(MARK).pop().trim() || 'panic'
        this.panics.set(threadId, why)
        message.body = { ...message.body, reason: 'exception', description: 'Panic', text: why }
      }
    }
    this.heard.fire(message)
  }
}
exports.Adapter = Adapter
