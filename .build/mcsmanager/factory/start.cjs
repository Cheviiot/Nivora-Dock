const fs = require('node:fs')
const {createHash} = require('node:crypto')
const {spawnSync} = require('node:child_process')
const {version, installer, mods} = require('./release.json')

function java(...args) {
  const child = spawnSync('java', args, {stdio:'inherit'})
  if (child.status !== 0) throw child.error || Error('Java exited: ' + child.status)
}

async function install(path, url, hash, algo='sha512') {
  const digest = data => createHash(algo).update(data).digest('hex')
  if (fs.existsSync(path)) {
    if (digest(fs.readFileSync(path)) !== hash) throw Error('Check modified file: ' + path)
    return
  }
  console.log('Installing', path)
  const response = await fetch(url, {signal:AbortSignal.timeout(180000)})
  if (!response.ok) throw Error(response.status + ' ' + url)
  const data = Buffer.from(await response.arrayBuffer())
  if (digest(data) !== hash) throw Error('Hash mismatch: ' + path)
  fs.mkdirSync(require('node:path').dirname(path), {recursive:true})
  fs.writeFileSync(path + '.part', data)
  fs.renameSync(path + '.part', path)
}

async function start() {
  if (!/^eula=true\s*$/m.test(fs.readFileSync('eula.txt','utf8'))) throw Error('Review https://aka.ms/MinecraftEULA')
  const args = 'libraries/net/neoforged/neoforge/' + version + '/unix_args.txt'
  if (!fs.existsSync(args) || !fs.existsSync('.installed-' + version)) {
    await install('installer.jar', installer.url, installer.sha256, 'sha256')
    java('-Xmx2G','-jar','installer.jar','--installServer')
    fs.writeFileSync('.installed-' + version, '')
  }
  for (const mod of mods) {
    const root = mod.side === 'client' ? 'automodpack/host-modpack/main/' : ''
    await install(root + 'mods/' + mod.file, mod.url, mod.hashes.sha512)
  }
  java('@memory.txt', '@' + args, 'nogui')
}
start().catch(err => {console.error(err); process.exitCode = 1})
