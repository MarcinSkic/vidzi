// Writes `latest.json`, which installed copies of Vidzi read to learn about a new version, next to
// the installer built by `pnpm tauri:release`. Run by `release-build.mjs`.
import { Buffer } from 'node:buffer'
import { readFileSync, writeFileSync } from 'node:fs'
import { join } from 'node:path'

const BUNDLE_DIR = 'src-tauri/target/release/bundle/nsis'
const RELEASES_URL = 'https://github.com/MarcinSkic/vidzi/releases/download'

const version = /^version = "(.+)"$/m.exec(readFileSync('src-tauri/Cargo.toml', 'utf8'))?.[1]
if (!version)
  throw new Error('No version in src-tauri/Cargo.toml')

const installer = `Vidzi_${version}_x64-setup.exe`
// Missing when the build was not the signed one; then there is nothing to publish.
const signature = readFileSync(join(BUNDLE_DIR, `${installer}.sig`), 'utf8').trim()
// The signature carries the version (`requireSignedVersion`), so an old `.sig` is caught here.
const trustedComment = Buffer.from(signature, 'base64').toString('utf8')
if (!trustedComment.includes(`version:${version}`))
  throw new Error(`${installer}.sig was not signed for version ${version}`)

const target = join(BUNDLE_DIR, 'latest.json')
writeFileSync(target, `${JSON.stringify({
  version,
  platforms: {
    'windows-x86_64': {
      url: `${RELEASES_URL}/v${version}/${installer}`,
      signature,
    },
  },
}, null, 2)}\n`)
console.log(target)
