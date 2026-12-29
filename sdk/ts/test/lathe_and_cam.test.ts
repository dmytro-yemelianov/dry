import assert from 'node:assert/strict';
import test, { describe } from 'node:test';
import {
  latheFacingOps,
  latheTurningOps,
  pocketOps,
  PocketOptions,
  checkToolHolderCollision,
  reverseToolpath,
  resolveIr,
  RESOLVE_PARAMS,
  Op,
  Toolpath,
  ToolHolder,
} from '../src/index';

describe('CNC Lathe & Advanced CAM Suite', () => {
  // Every cut of the lathe generators came out as a G0 rapid, so they refuse (#386).
  test('lathe facing refuses', () => {
    assert.throws(
      () =>
        latheFacingOps({
          stock_diameter: 50.0,
          target_z: 0.0,
          clearance_x: 2.0,
          clearance_z: 2.0,
          feedrate: 300.0,
          spindle_rpm: 1200.0,
          passes: 2,
          depth_per_pass: 1.0,
        }),
      /disabled.*rapid.*#386/,
    );
  });

  test('lathe OD turning refuses', () => {
    assert.throws(
      () =>
        latheTurningOps({
          raw_diameter: 40.0,
          target_diameter: 30.0,
          cut_length: 25.0,
          depth_of_cut: 2.0,
          finish_allowance: 0.5,
          clearance_x: 1.5,
          clearance_z: 1.5,
          rough_feedrate: 250.0,
          finish_feedrate: 150.0,
          spindle_rpm: 1400.0,
        }),
      /disabled.*rapid.*#386/,
    );
  });

  test('helical pocket entry refuses and plain entry works', () => {
    const pocket = {
      shape: 'rect', x: 0, y: 0, width: 20, height: 20, toolDiameter: 6, depth: 2,
    } as const;
    // Not in the SDK's type, but the engine reads it.
    const withHelix = (helicalEntry: boolean) =>
      pocketOps({ ...pocket, helicalEntry } as PocketOptions);
    assert.throws(() => withHelix(true), /helical.*wall.*#386/);
    const plain = pocketOps(pocket);
    assert(plain.length > 0);
    assert.deepEqual(withHelix(false), plain);
  });

  test('checks 5-axis tool holder collision against stock bounds', () => {
    const ops: Op[] = [
      { op: 'orient', i: 0.0, j: 0.0, k: 1.0 },
      { op: 'move', x: 20.0, y: 20.0, z: -10.0 },
    ];
    const toolpath = resolveIr(ops, RESOLVE_PARAMS);
    const holder: ToolHolder = {
      holder_diameter: 40.0,
      stickout_length: 5.0, // Short stickout causes plunge collision
      collet_diameter: 30.0,
      collet_length: 20.0,
    };
    // Stock bounds: [min_x, max_x, min_y, max_y, min_z, max_z]
    const stockBounds: [number, number, number, number, number, number] = [
      0.0, 100.0, 0.0, 100.0, -50.0, 0.0,
    ];

    const findings = checkToolHolderCollision(toolpath, holder, stockBounds);
    assert(findings.length > 0);
    assert.equal(findings[0].code, 'TOOL_HOLDER_COLLISION');
  });

  test('reverses resolved toolpath into L1 operations', () => {
    const ops: Op[] = [
      { op: 'temperature', nozzle: 210.0 },
      { op: 'fan', speed: 0.75 },
      { op: 'move', x: 0.0, y: 0.0, z: 0.2 },
      { op: 'move', x: 20.0, y: 0.0, z: 0.2 },
    ];
    const toolpath = resolveIr(ops, RESOLVE_PARAMS);
    const reversedOps = reverseToolpath(toolpath);

    assert(reversedOps.length > 0);
    const hasTemp = reversedOps.some(
      (op) => op.op === 'temperature' && op.nozzle === 210.0
    );
    assert.equal(hasTemp, true);
  });
});
