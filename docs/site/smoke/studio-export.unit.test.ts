// @vitest-environment node
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_MACRO_OPTIONS,
  buildExportText,
  exportRefusal,
  type ExportContext,
} from '../../../web/src/data/exporters';
import { MACRO_LIBRARY } from '../../../web/src/data/macros';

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

describe('Studio export reads every word of a line (#402)', () => {
  const loaded = (first: string) => context({ imported: true, gcodeLines: [first, 'G1 X30 E1'] });

  it.each(['G21 G90 M83', 'g21 g90 m83', 'G90M83', 'N10 G90 M83*57', 'M83 G1 X1 E1', 'G90 (mm) M83 ; M82'])(
    'sees the mode in "%s"',
    (first) => {
      expect(exportRefusal(loaded(first))).toBeNull();
    },
  );

  it.each(['G21 G90 ; M83', 'G90 (M83)', 'M117 use M83', 'G1 X1 ; E5'])('finds no mode in "%s"', (first) => {
    expect(exportRefusal(loaded(first))).toMatch(/neither M82 nor M83/);
  });

  it('sees an extruding move in lower case and without G', () => {
    for (const move of ['g1x30e1', 'G90 G1 X30 E1', 'X30 E1']) {
      expect(exportRefusal(context({ imported: true, gcodeLines: [move] }))).toMatch(/neither/);
    }
  });
});

describe('Studio export refuses the purge line next to other E values (#402)', () => {
  const macro = MACRO_LIBRARY.find((m) => m.id === 'adaptive_purge_line')!.generateGcode({}, 'marlin').split('\n');
  const design = ['G1 F1000 X30 E0.748353'];

  for (const format of ['gcode', 'gcode-macros'] as const) {
    for (const relativeE of [false, true]) {
      it(`refuses it in a design: ${format}, relativeE ${relativeE}`, () => {
        for (const gcodeLines of [[...macro, ...design], [...design, ...macro]]) {
          const ctx = context({ format, gcodeLines, macros: options({ relativeE }) });
          expect(exportRefusal(ctx)).toMatch(/purge line.*#402/s);
          expect(() => buildExportText(ctx)).toThrow(/#402/);
        }
      });
    }
  }

  it('refuses it in a loaded file that does not declare M82 before it', () => {
    for (const gcodeLines of [[...macro, 'M82', 'G1 X1 E1'], ['M83', 'G1 X1 E1', ...macro]]) {
      expect(exportRefusal(context({ format: 'gcode', imported: true, gcodeLines }))).toMatch(/#402/);
    }
  });

  it('keeps it in a loaded file that is in M82', () => {
    const ctx = context({ format: 'gcode', imported: true, gcodeLines: ['M82', 'G1 X1 E1', ...macro] });
    expect(exportRefusal(ctx)).toBeNull();
  });
});

describe('Studio macros known to be wrong are refused (#402)', () => {
  it.each(['coasting_seam_wipe', 'laser_ramp_leadin'])('%s', (id) => {
    const macro = MACRO_LIBRARY.find((m) => m.id === id)!;
    expect(macro.disabled).toMatch(/#402/);
    for (const target of ['klipper', 'marlin', 'bambu', 'dry_ir'] as const) {
      expect(() => macro.generateGcode({}, target)).toThrow(/#402/);
    }
    expect(() => macro.generateOps({})).toThrow(/#402/);
  });
});
