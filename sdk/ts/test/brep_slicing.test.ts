import { describe, it } from 'node:test';
import assert from 'node:assert';
import { sliceStepSolid, sliceBrepAssembly, sliceBrepAssemblyCsg } from '../src/index';

describe('STEP slicing is disabled (#402)', () => {
  const step = "ISO-10303-21;\nDATA;\n#100 = CYLINDRICAL_SURFACE('', #10, 20.0);\nENDSEC;\n";

  for (const [name, call] of [
    ['sliceStepSolid', () => sliceStepSolid(step)],
    ['sliceBrepAssembly', () => sliceBrepAssembly([step])],
    ['sliceBrepAssemblyCsg', () => sliceBrepAssemblyCsg([step], [step])],
  ] as const) {
    it(`${name} throws`, () => {
      assert.throws(call, /STEP slicing is disabled[\s\S]*#402/);
    });
  }
});
