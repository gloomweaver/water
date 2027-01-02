// Checks which scopes the grammar gives to pieces of code, and that every Water file in the repository ends in plain code.
const fs = require('node:fs')
const path = require('node:path')
const oniguruma = require('vscode-oniguruma')
const { Registry, INITIAL, parseRawGrammar } = require('vscode-textmate')

const wasm = fs.readFileSync(require.resolve('vscode-oniguruma/release/onig.wasm'))
const file = path.join(__dirname, '../syntaxes/water.tmLanguage.json')
// A stand-in for the HTML grammar, with the part that matters: texts in quotes
const html = { scopeName: 'text.html.basic', patterns: [{ name: 'string.html', begin: '"', end: '"' }, { name: 'tag.html', match: '</?[a-z]+' }] }

const CALL = 'entity.name.function.call'

const lines = [
  // code, then pieces of it with a scope that each must have
  ['fn area(self, by: Int) -> Int:', { fn: 'storage.type.function', area: 'entity.name.function.water', by: 'variable.parameter', Int: 'support.type' }],
  ['  fn +(self, b: Vec) -> Vec:', { fn: 'storage.type.function', '+': 'entity.name.function.water', b: 'variable.parameter', Vec: 'entity.name.type' }],
  ['  let n = xs.len()  # how many', { let: 'storage.type', n: 'variable.other.definition', len: 'entity.name.function.call', 'how many': 'comment' }],
  ['  grow(name!, by: 2)', { grow: 'entity.name.function.call', name: 'variable.other.water', '!': 'keyword.operator', 2: 'constant.numeric' }],
  ['  xs.push!(3)', { push: 'entity.name.function.call', '!': 'keyword.operator.mutate', 3: 'constant.numeric' }],
  ['  "a {b.c + 1} {{d}} \\n"', { 'a ': 'string', '+': 'keyword.operator', c: 'variable.other.property', '{{': 'constant.character.escape', '\\n': 'constant.character.escape' }],
  ['  f("{g("x")}", y)', { x: 'string', y: 'variable.other.water' }],
  ['  io.print("{ffi.run("42 apples", number)}")', { ffi: 'source.water', run: 'entity.name.function.call', '42': 'string', apples: 'string', number: 'variable.other.water' }],
  ['  f("a {g("b {h("c")} d")} e", x)', { a: 'string', g: 'entity.name.function.call', b: 'string', h: 'entity.name.function.call', c: 'string', d: 'string', e: 'string', x: 'variable.other.water' }],
  ["  c == '\"' or c == '{'", { or: 'keyword.operator.word' }],
  ['  fs.read(p, in: scratch)', { in: 'variable.parameter' }],
  ['#import "sqlite3.h"', { '#import': 'keyword.control.directive', sqlite3: 'string' }],
  ['error FsError:', { error: 'storage.type', FsError: 'entity.name.type' }],
  ['enum When:', { enum: 'storage.type', When: 'entity.name.type' }],
  ['  log.error("x")', { error: 'entity.name.function.call' }],
  ['  let q = sql"select {id} from t"', { sql: 'entity.name.function.macro', id: 'variable.other.water', select: 'meta.embedded.block.sql' }],
  ['  let p = html!:', { let: 'storage.type', html: 'entity.name.function.macro' }],
  ['    <li class="{item.kind}">it\'s {n}</li>', { '<li': 'tag.html', kind: 'variable.other.property', '\'s': 'meta.embedded.block.html' }],
  ['    {for x in xs:', { for: 'keyword.control' }],
  ['      html!:', { html: 'entity.name.function.macro' }],
  ['        <b>{x}</b>', { '<b': 'tag.html', x: 'variable.other' }],
  ['    }', {}],
  ['    </ul>', { '</ul': 'tag.html' }],
  ['  let after = 1', { let: 'storage.type', after: 'variable.other.definition', '!html': 'after' }],
  ['  w!:', { w: 'entity.name.function.macro' }],
  ['    it\'s "raw" # text', { raw: 'string.unquoted.raw', text: 'string.unquoted.raw' }],
  ['const MAX_SIZE = 1_000', { const: 'storage.type', '1_000': 'constant.numeric' }],
  ['fn go(p: CPtr, ffi: cap Ffi.Unsafe) -> Never:', { cap: 'storage', Ffi: 'type', Unsafe: 'type', Never: 'type' }],
  ['impl Log for Quiet:', { impl: 'storage.type', Log: 'entity.name.type', for: 'storage.type', Quiet: 'entity.name.type' }],
  ['  private n: Int = 0', { private: 'storage.modifier', n: 'variable', Int: 'support.type' }],
  ['  let private = 1', { private: 'variable.other.definition' }],
  ['  fs.read(p) else(e):', { else: 'keyword.control', e: 'variable' }],
  ['  return FsError.Denied(msg: "x")', { FsError: 'type', Denied: 'type' }],
  ['  let ok = all i in 0..n, j in i..n: xs.any(all)', { all: 'keyword.control', i: 'variable.other.definition', in: 'keyword.control', any: 'entity.name.function.call' }],
  ['  let all = any(x)', { all: 'variable.other.definition', any: 'entity.name.function.call' }],
  ['type UserId = new Int', { type: 'storage.type', UserId: 'entity.name.type', new: 'storage.type.new', Int: 'support.type' }],
  ['type Id<T> = new [Str]', { Id: 'entity.name.type', T: 'type', new: 'storage.type.new', Str: 'support.type' }],
  ['  let new = Chan.new()', { new: 'variable.other.definition', Chan: 'type' }],
  ['  let enum = When.Auto', { enum: 'variable.other.definition', When: 'type' }],
  ['  req.body |> notes.add |> twice |> .show() |> f(_)', { '|>': 'keyword.operator.arrow', notes: 'variable.other', add: 'entity.name.function.call', twice: 'entity.name.function.call', show: 'entity.name.function.call', f: 'entity.name.function.call' }],
  ['  let b = xs.map x => x + 1 |> .filter (y) => y > 2', { map: 'entity.name.function.call', x: 'variable.other', filter: 'entity.name.function.call', '=>': 'keyword.operator.arrow' }],
  ['  let c = if ok then x => x else y => y', { then: 'keyword.control', else: 'keyword.control' }],
  ['  let a = scope.spawn load(url)', { scope: 'variable.other.water', spawn: CALL, load: CALL, url: 'variable.other.water' }],
  ['  scope.spawn done.send(fill("bath", 900))', { scope: 'variable.other.water', spawn: CALL, done: 'variable.other.water', send: CALL, fill: CALL }],
  ['  later f.g<Int>(1)', { later: CALL, f: 'variable.other.water', g: CALL, Int: 'support.type' }],
  ['  f(a) g(x)', { f: CALL, a: 'variable.other.water', g: CALL }],
  ['  scope.spawn grow!(3)', { spawn: CALL, grow: CALL, '!': 'keyword.operator.mutate' }],
  ['  scope.spawn catch run(2)', { spawn: CALL, catch: 'keyword.control', run: CALL }],
  ['  scope.spawn:', { scope: 'variable.other.water', spawn: CALL }],
  ['  let c = scope.on_exit:  # Last', { c: 'variable.other.definition', on_exit: CALL, Last: 'comment' }],
  ['  words.fold(0) (best, word) => max(best, word)', { fold: CALL, best: 'variable.other.water', max: CALL }],
  ['  Simd.load<U8, 16>(text, at: a < b)', { load: CALL, U8: 'support.type', text: 'variable.other.water', b: 'variable.other.water' }],
  ['  $..head:', { head: 'variable.other.property' }],
  ['  if a.b:', { if: 'keyword.control', b: 'variable.other.property' }],
  ['    x -> for y in a.b:  # all', { b: 'variable.other.property', all: 'comment' }],
  ['  while not done.ready:', { ready: 'variable.other.property' }],
  ['  assert load(1) == 2', { assert: 'variable.other.water', load: CALL }],
  ['  let y = a if b(1) else c(2)', { a: 'variable.other.water', b: CALL, c: CALL }],
  ['  return a and f(x) or b not in g(x)', { a: 'variable.other.water', f: CALL, g: CALL }]
]

async function main() {
  await oniguruma.loadWASM(wasm)
  const registry = new Registry({
    onigLib: Promise.resolve({ createOnigScanner: s => new oniguruma.OnigScanner(s), createOnigString: s => new oniguruma.OnigString(s) }),
    loadGrammar: async scope => scope === 'source.water' ? parseRawGrammar(fs.readFileSync(file, 'utf8'), file) : scope === 'text.html.basic' ? html : null
  })
  const grammar = await registry.loadGrammar('source.water')
  let bad = 0
  const fail = text => { bad++; console.log(text) }
  let stack = INITIAL
  for (const [line, want] of lines) {
    const r = grammar.tokenizeLine(line, stack)
    stack = r.ruleStack
    for (const [piece, scope] of Object.entries(want)) {
      if (piece === '!html') {
        if (r.tokens.some(t => t.scopes.join(' ').includes('html'))) fail(`html goes on in ${line}`)
        continue
      }
      const at = /^\w+$/.test(piece) ? line.search(new RegExp(`(?<!\\w)${piece}(?!\\w)`)) : line.indexOf(piece)
      const token = r.tokens.find(t => t.startIndex <= at && at < t.endIndex)
      if (!token.scopes.join(' ').includes(scope)) fail(`${line}\n  \`${piece}\` should be ${scope}, but is ${token.scopes.join(' ')}`)
    }
  }
  const root = path.join(__dirname, '../../..')
  let count = 0
  for (const dir of ['compiler', 'std', 'examples', 'tests/run', 'bench']) {
    for (const name of fs.readdirSync(path.join(root, dir)).filter(n => n.endsWith('.water') && n !== 'files.water')) {
      let s = INITIAL
      count++
      fs.readFileSync(path.join(root, dir, name), 'utf8').split('\n').forEach((line, i) => {
        // Something at the start of a line that no block of raw text can hold means that all of them have ended.
        const r = grammar.tokenizeLine(line, s)
        s = r.ruleStack
        if (/^(fn|struct|test) /.test(line) && (s.depth > 1 || r.tokens[0].scopes.length < 2)) fail(`${dir}/${name}:${i + 1}: still inside something`)
      })
    }
  }
  console.log(`grammar: ${lines.length} lines and ${count} files, ${bad} wrong`)
  process.exitCode = bad ? 1 : 0
}
main()
