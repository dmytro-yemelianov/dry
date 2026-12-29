// @vitest-environment node
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_MACRO_OPTIONS,
  buildExportText,
  exportRefusal,
  type ExportContext,
} from '../../../web/src/data/exporters';

const context = (over: Partial<ExportContext> = {}): ExportContext => ({
  format: 'gcode-macros',
  gcodeLines: ['G1 F1000 X30 E0.748353', 'G1 Y30 E0.748353'],
  ops: [],
  metrics: null,
  macros: DEFAULT_MACRO_OPTIONS,
  machine: {
    id: 'm',
    name: 'm',
    manufacturer: 'x',
    build_volume: { x: [0, 250], y: [0, 210], z: [0, 220] },
  } as ExportContext['machine'],
  params: { print_speed: 1000, travel_speed: 8000, dia: 1.75 },
  designLabel: 'square',
  imported: false,
  ...over,
});
const options = (over: Partial<ExportContext['macros']>) => ({ ...DEFAULT_MACRO_OPTIONS, ...over });

describe('Studio export refuses to mix absolute mode with relative extrusion (#402)', () => {
  it('refuses the default macro export of a design, whose E values are relative', () => {
    expect(exportRefusal(context())).toMatch(/M82.*relative.*#402.*Relative E/s);
    expect(() => buildExportText(context())).toThrow(/#402/);
  });

  it('refuses when only the prime line declares M82', () => {
    expect(exportRefusal(context({ macros: options({ header: false }) }))).toMatch(/#402/);
  });

  it('exports with Relative E, and without any declaration', () => {
    expect(buildExportText(context({ macros: options({ relativeE: true }) }))).toContain('M83');
    const bare = options({ header: false, primeLine: false });
    expect(buildExportText(context({ macros: bare }))).not.toContain('M82');
  });

  it('leaves imported G-code that declares its own mode alone', () => {
    const own = context({ imported: true, gcodeLines: ['M82 ; absolute', 'G1 X30 E1'] });
    expect(buildExportText(own)).toContain('G1 X30 E1');
  });

  it('refuses imported G-code that declares no mode, in either setting', () => {
    for (const relativeE of [false, true]) {
      const ctx = context({ imported: true, macros: options({ relativeE }) });
      expect(exportRefusal(ctx)).toMatch(/neither M82 nor M83.*#402/s);
    }
  });

  it('keeps the other formats, and a body that extrudes nothing', () => {
    expect(exportRefusal(context({ format: 'gcode' }))).toBeNull();
    expect(exportRefusal(context({ gcodeLines: ['G0 X1', 'G1 X2 F100'] }))).toBeNull();
  });
});
