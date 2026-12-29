// Runs the built server over stdio, as a client does.
const { test } = require('node:test');
const assert = require('node:assert');
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const server = path.join(__dirname, '..', 'dist', 'index.js');

function call(name, args) {
  const request = { jsonrpc: '2.0', id: 1, method: 'tools/call', params: { name, arguments: args } };
  const run = spawnSync(process.execPath, [server], { input: `${JSON.stringify(request)}\n`, encoding: 'utf8' });
  const response = JSON.parse(run.stdout.split('\n')[0]);
  if (response.error) return { error: response.error.message };
  return JSON.parse(response.result.content[0].text);
}

test('the safety check never answers safe, and says what it did not check', () => {
  for (const gcode of ['G1X300 Y10', 'G01 X300', 'N1 G1 X300', 'G91\nG1 X200\nG1 X200', 'M104S999', '']) {
    const result = call('dry_verify_safety', { gcode });
    assert.notStrictEqual(result.is_machine_safe, true, gcode);
    assert.strictEqual(result.is_machine_safe, null, gcode);
    assert.match(result.summary, /NOT VERIFIED.*#402.*dry review-gcode/);
  }
});

test('the safety check still rejects what it does see', () => {
  const result = call('dry_verify_safety', { gcode: 'G1 X300 Y10' });
  assert.strictEqual(result.is_machine_safe, false);
  assert.strictEqual(result.violations.length, 1);
});

test('an unknown machine is refused instead of checked against another one', () => {
  assert.match(call('dry_verify_safety', { gcode: 'G1 X240', machine_id: 'ender3' }).error, /ender3.*#402/);
});

test('a generated toolpath does not claim a passed audit', () => {
  const result = call('dry_generate_toolpath', { pattern: 'spiral_vase', height_mm: 0.4 });
  assert.strictEqual(result.safety_audit.passed, null);
  assert.match(result.safety_audit.notChecked, /#402/);
  assert.match(result.gcode, /G1 X/);
});

test('the pocket tool is refused', () => {
  const result = call('dry_generate_pocket', { width_mm: 20, height_mm: 20, depth_mm: 2, tool_diameter_mm: 6 });
  assert.match(result.error, /outside the pocket.*#402.*dry generate pocket/);
});

test('every macro is refused, and no refusal recommends the purge line', () => {
  for (const macro_name of ['adaptive_purge_line', 'nozzle_prime_blob', 'coasting_seam_wipe', 'chamber_heatsoak']) {
    const { error } = call('dry_generate_macro', { macro_name });
    assert.match(error, /#402/, macro_name);
    assert.doesNotMatch(error, /still works/);
  }
  assert.match(call('dry_generate_macro', { macro_name: 'adaptive_purge_line' }).error, /28\.8 mm/);
});
