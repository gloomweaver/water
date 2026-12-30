// Puts the extension and the packages it needs into dist/extension.js, and the licenses of these packages next to it.
const fs = require('node:fs')
const path = require('node:path')
const esbuild = require('esbuild')

const made = esbuild.buildSync({
  absWorkingDir: __dirname,
  entryPoints: ['src/extension.js'],
  outfile: 'dist/extension.js',
  bundle: true,
  platform: 'node',
  format: 'cjs',
  external: ['vscode'],
  minify: true,
  metafile: true
})
const packages = new Set()
for (const file of Object.keys(made.metafile.inputs)) {
  const at = file.lastIndexOf('node_modules/')
  if (at < 0) continue
  const [scope, name] = file.slice(at + 13).split('/')
  packages.add(file.slice(0, at + 13) + (scope.startsWith('@') ? `${scope}/${name}` : scope))
}
const texts = [...packages].sort().map(p => {
  const dir = path.join(__dirname, p)
  const { name, version } = JSON.parse(fs.readFileSync(path.join(dir, 'package.json'), 'utf8'))
  const license = fs.readdirSync(dir).find(f => /^(licen[sc]e|copying)/i.test(f))
  if (!license) throw new Error(`${name} has no license file`)
  return `${name} ${version}\n\n${fs.readFileSync(path.join(dir, license), 'utf8').trim()}\n`
})
fs.writeFileSync(path.join(__dirname, 'dist/licenses.txt'), `dist/extension.js contains these packages.\n\n${texts.join('\n' + '-'.repeat(80) + '\n\n')}`)
fs.copyFileSync(path.join(__dirname, '../../LICENSE'), path.join(__dirname, 'dist/LICENSE'))
