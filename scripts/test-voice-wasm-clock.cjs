// Run the frontend clock in real wasm, with a deterministic browser Date shim.
// Also reproduce the Instant panic that previously aborted Transcribe clicks.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { execFileSync } = require('node:child_process');

async function main() {
  const root = path.resolve(__dirname, '..');
  const board = fs.readFileSync(path.join(root, 'frontend/src/board.rs'), 'utf8');
  assert.doesNotMatch(board, /std::time::Instant::now\s*\(/, 'voice code must not use the unsupported wasm clock');
  const app = fs.readFileSync(path.join(root, 'frontend/src/app.rs'), 'utf8');
  const clock = app.match(/pub fn now_ms\(\) -> u64 \{[\s\S]*?\n\}/)?.[0];
  assert.ok(clock, 'extract the actual shared frontend clock');
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'taskitty-clock-'));
  try {
    const source = `
mod js_sys {
    pub struct Date;
    #[link(wasm_import_module = "browser")]
    extern "C" { fn date_now() -> f64; }
    impl Date { pub fn now() -> f64 { unsafe { date_now() } } }
}
${clock}
#[no_mangle]
pub extern "C" fn old_clock() { let _ = std::time::Instant::now(); }
#[no_mangle]
pub extern "C" fn elapsed_seconds() -> f64 {
    let started = now_ms();
    now_ms().saturating_sub(started) as f64 / 1000.0
}
`;
    const input = path.join(dir, 'clock.rs');
    const output = path.join(dir, 'clock.wasm');
    fs.writeFileSync(input, source);
    execFileSync('rustc', [input, '--crate-type', 'cdylib', '--target', 'wasm32-unknown-unknown', '-o', output], { stdio: 'inherit' });
    let samples = [1000, 2250];
    const { instance } = await WebAssembly.instantiate(fs.readFileSync(output), {
      browser: { date_now: () => samples.shift() },
    });
    assert.throws(() => instance.exports.old_clock(), WebAssembly.RuntimeError);
    assert.equal(instance.exports.elapsed_seconds(), 1.25);
    samples = [2250, 1000];
    assert.equal(instance.exports.elapsed_seconds(), 0, 'clock adjustments must not underflow');
    console.log('PASS: old Instant traps in wasm; actual frontend clock returns elapsed time and handles backward adjustments.');
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
