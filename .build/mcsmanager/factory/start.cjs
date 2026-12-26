const fs = require('node:fs')
const {createHash} = require('node:crypto')
const {setTimeout: wait} = require('node:timers/promises')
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
  let data
  for (let attempt = 1; attempt <= 4; attempt++) {
    try {
      const response = await fetch(url, {signal:AbortSignal.timeout(180000)})
      if (!response.ok) throw Error(response.status + ' ' + url)
      data = Buffer.from(await response.arrayBuffer())
      break
    } catch (err) {
      if (attempt === 4) throw err
      console.warn(new URL(url).hostname, err.cause?.message || err.message)
      await wait(1000 * 2 ** attempt)
    }
  }
  if (digest(data) !== hash) throw Error('Hash mismatch: ' + path)
  fs.mkdirSync(require('node:path').dirname(path), {recursive:true})
  fs.writeFileSync(path + '.part', data)
  fs.renameSync(path + '.part', path)
}

// Report the reachability of update sources without blocking an offline install.
async function checkSources() {
  const urls = [installer.url, mods[0].url,
    'https://libraries.minecraft.net/', 'https://piston-data.mojang.com/']
  await Promise.all(urls.map(async url => {
    const host = new URL(url).hostname
    try {
      const addresses = await require('node:dns').promises.lookup(host, {all:true})
      console.log(host, addresses.map(a => a.address).join(', '))
      const res = await fetch(url, {method:'HEAD', signal:AbortSignal.timeout(12000)})
      console.log(host, 'HTTP', res.status)
    } catch (err) {
      console.warn(host, err.cause?.message || err.message)
    }
  }))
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
  if (process.argv.includes('--prepare-only')) return
  if (!fs.existsSync('world/level.dat')) await checkSources()
  java('@memory.txt', '@' + args, 'nogui')
}
start().catch(err => {console.error(err); process.exitCode = 1})
