// `pnpm tauri:release`: the release build, signed for the updater, and then `latest.json`.
// The private key is always in the same place outside the repo; this script asks for its password.
import { Buffer } from 'node:buffer'
import { spawnSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { join } from 'node:path'
import process from 'node:process'
import { createInterface } from 'node:readline/promises'
import { Writable } from 'node:stream'

const KEY_FILE = join(homedir(), '.tauri', 'vidzi.key')
const TAURI_CLI = 'node_modules/@tauri-apps/cli/tauri.js'

if (!existsSync(KEY_FILE))
  fail(`No signing key: ${KEY_FILE}. See "The signing key" in .claude/docs/build.md.`)
const { pubkey } = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8')).plugins.updater
if (!pubkey)
  fail('plugins.updater.pubkey in src-tauri/tauri.conf.json is empty: the app could never be updated.')

// The CLI does not ask: without this variable it assumes an empty password.
const password = process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ?? await askPassword()
checkKey()

run([
  TAURI_CLI,
  'build',
  '--config',
  'src-tauri/tauri.release.conf.json',
], {
  // The CLI accepts a path here, so the key itself is never in the environment.
  TAURI_SIGNING_PRIVATE_KEY: KEY_FILE,
  TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password,
})
run(['scripts/latest-json.mjs'])

async function askPassword() {
  process.stdout.write('Password of the signing key (not shown): ')
  // Readline echoes what is typed to its output, so it gets one that drops everything.
  const silent = new Writable({
    write: (_chunk, _encoding, done) => done(),
  })
  const readline = createInterface({ input: process.stdin, output: silent, terminal: true })
  // Ctrl+C reaches readline, not the process.
  readline.on('SIGINT', () => process.exit(130))
  const answer = await readline.question('')
  readline.close()
  process.stdout.write('\n')
  return answer
}

/** Signs a small file first: the build takes minutes and would fail only at its end. */
function checkKey() {
  const dir = mkdtempSync(join(tmpdir(), 'vidzi-sign-'))
  try {
    const file = join(dir, 'test.txt')
    writeFileSync(file, 'test')
    const { status, stderr } = spawnSync(process.execPath, [TAURI_CLI, 'signer', 'sign', file], {
      encoding: 'utf8',
      env: {
        ...process.env,
        TAURI_SIGNING_PRIVATE_KEY_PATH: KEY_FILE,
        TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password,
      },
    })
    if (status !== 0)
      fail(`The key does not work: ${stderr.trim()}`)
    if (keyId(readFileSync(`${file}.sig`, 'utf8')) !== keyId(pubkey))
      fail('The key does not belong to plugins.updater.pubkey: installed copies would reject the update.')
  }
  finally {
    rmSync(dir, { recursive: true })
  }
}

/** Minisign, for keys and signatures alike: the second line has 2 bytes of the algorithm, then 8 of the key's id. */
function keyId(encoded) {
  const secondLine = Buffer.from(encoded, 'base64').toString('utf8').split('\n')[1]
  return Buffer.from(secondLine, 'base64').subarray(2, 10).toString('hex')
}

function run(args, env = {}) {
  const { status } = spawnSync(process.execPath, args, {
    stdio: 'inherit',
    env: {
      ...process.env,
      ...env,
    },
  })
  if (status !== 0)
    process.exit(status ?? 1)
}

function fail(message) {
  // Not `process.exit`, which would skip the `finally` above.
  throw new Error(message)
}
