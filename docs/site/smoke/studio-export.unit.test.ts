// @vitest-environment node
import { readFileSync, readdirSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  DEFAULT_MACRO_OPTIONS,
  buildExportText,
  exportRefusal,
  injectMacro,
  movesZ,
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

  it('exports with Relative E, and refuses start macros that declare no mode', () => {
    expect(buildExportText(context({ macros: options({ relativeE: true }) }))).toContain('M83');
    for (const relativeE of [false, true]) {
      const bare = options({ header: false, primeLine: false, relativeE });
      expect(exportRefusal(context({ macros: bare }))).toMatch(/#402/);
    }
  });

  it('leaves imported G-code that declares its own mode alone', () => {
    const own = context({ imported: true, gcodeLines: ['M82 ; absolute', 'G1 X30 E1'] });
    expect(buildExportText(own)).toContain('G1 X30 E1');
  });

  it('refuses imported G-code that declares no mode, in either setting', () => {
    for (const relativeE of [false, true]) {
      const ctx = context({ imported: true, macros: options({ relativeE }) });
      expect(exportRefusal(ctx)).toMatch(/before the first mode word.*#402/s);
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

  it.each(['G21 ; M83', '(M83)', 'M117 use M83', 'RESPOND MSG="M83"', 'G1 X1 ; E5'])('finds no mode in "%s"', (first) => {
    expect(exportRefusal(loaded(first))).toMatch(/before the first mode word/);
  });

  it('sees an extruding move in lower case and without G', () => {
    for (const move of ['g1x30e1', 'G21 G1 X30 E1', 'X30 E1']) {
      expect(exportRefusal(context({ imported: true, gcodeLines: [move] }))).toMatch(/before the first mode word/);
    }
  });
});

type Firmware = 'marlin' | 'klipper';

/**
 * Filament pushed by each E move, as the firmware would read the text. Written apart from the code under
 * test: M82/M83 set the mode, on Marlin so do G90/G91, and G92 E sets the position.
 */
function pushes(text: string, firmware: Firmware, relative = true): number[] {
  let position = 0;
  const out: number[] = [];
  for (const raw of text.split('\n')) {
    const line = raw.split(';')[0].trim();
    const command = line.split(/\s+/)[0];
    const e = /(?:^|\s)E([-+]?[\d.]+)/.exec(line);
    if (command === 'M82') relative = false;
    else if (command === 'M83') relative = true;
    else if (command === 'G90' && firmware === 'marlin') relative = false;
    else if (command === 'G91' && firmware === 'marlin') relative = true;
    else if (command === 'G92' && e) position = Number(e[1]);
    else if (e && !command.startsWith('M')) {
      const push = relative ? Number(e[1]) : Number(e[1]) - position;
      position = relative ? position + push : Number(e[1]);
      out.push(Number(push.toFixed(6)));
    }
  }
  return out;
}

/** What each macro is meant to push. */
const OWN: Record<string, number[]> = {
  adaptive_purge_line: [15, 1, 12, -0.8],
  nozzle_prime_blob: [3],
  chamber_heatsoak: [],
  timelapse_park_shutter: [-0.8, 0.8],
};
const DESIGN = ['G1 F1000 X30 E0.748353', 'G1 Y30 E0.997804'];

describe('No export changes what the design or a built-in macro pushes (#402)', () => {
  it('knows every built-in macro', () => {
    const enabled = MACRO_LIBRARY.filter((m) => !m.disabled).map((m) => m.id);
    expect(enabled.sort()).toEqual(Object.keys(OWN).sort());
  });

  const exported: string[] = [];
  const cases = Object.keys(OWN).flatMap((id) =>
    (['start', 'end'] as const).flatMap((at) =>
      (['marlin', 'klipper'] as const).flatMap((firmware) =>
        (['marlin', 'klipper'] as const).map((target) => [id, at, firmware, target] as const),
      ),
    ),
  );

  it.each(cases)('%s at %s, %s machine, %s text', (id, at, firmware, target) => {
    const macro = MACRO_LIBRARY.find((m) => m.id === id)!;
    const gcodeLines = injectMacro(DESIGN, macro.generateGcode({}, target).split('\n'), macro.name, at);
    const machine = { ...context().machine, firmware };
    for (const [format, relativeE] of [['gcode', false], ['gcode-macros', false], ['gcode-macros', true]] as const) {
      const ctx = context({ format, gcodeLines, machine, macros: options({ relativeE }) });
      const refusal = exportRefusal(ctx);
      if (refusal) {
        expect(refusal).toMatch(/line \d+.*#402.*without macros/s);
        continue;
      }
      exported.push(`${id} ${at} ${firmware} ${target} ${format}`);
      const alone = pushes(buildExportText({ ...ctx, gcodeLines: DESIGN }), firmware);
      // The export's own prime line comes before an injected start macro.
      const primed = alone.length - DESIGN.length;
      const expected =
        at === 'start' ? [...alone.slice(0, primed), ...OWN[id], ...alone.slice(primed)] : [...alone, ...OWN[id]];
      expect(pushes(buildExportText(ctx), firmware)).toEqual(expected);
    }
  });

  it('still exports the combinations that are right', () => {
    expect(exported).toContain('nozzle_prime_blob start klipper marlin gcode-macros');
    expect(exported.filter((c) => /^(adaptive_purge_line|nozzle_prime_blob) end/.test(c))).toEqual([]);
    expect(exported).toContain('chamber_heatsoak start marlin marlin gcode-macros');
    expect(exported).toContain('chamber_heatsoak end klipper marlin gcode-macros');
  });

  it('exports a design without macros as before', () => {
    expect(exportRefusal(context({ format: 'gcode', gcodeLines: DESIGN }))).toBeNull();
  });

  it('names the macro and the line', () => {
    const blob = MACRO_LIBRARY.find((m) => m.id === 'nozzle_prime_blob')!;
    const gcodeLines = injectMacro(DESIGN, blob.generateGcode({}, 'marlin').split('\n'), blob.name, 'start');
    const ctx = context({ gcodeLines, macros: options({ relativeE: true }) });
    expect(exportRefusal(ctx)).toMatch(/Corner Nozzle Prime Blob.*line \d+ \(G1 F1000 X30 E0.748353\)/s);
  });

  it('refuses a macro that leaves a loaded file in another mode', () => {
    const gcodeLines = injectMacro(['M83', 'G1 X1 E1'], ['G90'], 'Mine', 'end');
    expect(exportRefusal(context({ format: 'gcode', imported: true, gcodeLines }))).toMatch(/Mine.*#402/s);
    const absolute = injectMacro(['M82', 'G1 X1 E1'], ['G90'], 'Mine', 'end');
    expect(exportRefusal(context({ format: 'gcode', imported: true, gcodeLines: absolute }))).toBeNull();
  });
});

/** Loaded files whose E values are absolute, and one whose are relative. */
const FILES: Record<string, string[]> = {
  M82: ['M82', 'G1 X30 E1', 'G1 X40 E2'],
  'M82 and G92': ['M82', 'G92 E0', 'G1 X30 E1', 'G1 X40 E2'],
  'G90 only': ['G90', 'G1 X30 E1', 'G1 X40 E2'],
  undeclared: ['G1 X30 E1', 'G1 X40 E2'],
  M83: ['M83', 'G1 X30 E1', 'G1 X40 E1'],
};

describe('No export changes what a loaded file or a built-in macro pushes (#402)', () => {
  const exported: string[] = [];
  const cases = Object.keys(FILES).flatMap((file) =>
    Object.keys(OWN).flatMap((id) =>
      (['start', 'end'] as const).flatMap((at) =>
        (['marlin', 'klipper'] as const).flatMap((firmware) =>
          (['marlin', 'klipper'] as const).map((target) => [file, id, at, firmware, target] as const),
        ),
      ),
    ),
  );

  it.each(cases)('%s file, %s at %s, %s machine, %s text', (file, id, at, firmware, target) => {
    const macro = MACRO_LIBRARY.find((m) => m.id === id)!;
    const gcodeLines = injectMacro(FILES[file], macro.generateGcode({}, target).split('\n'), macro.name, at);
    const machine = { ...context().machine, firmware };
    for (const [format, relativeE] of [['gcode', false], ['gcode-macros', false], ['gcode-macros', true]] as const) {
      const ctx = context({ format, gcodeLines, machine, imported: true, macros: options({ relativeE }) });
      const refusal = exportRefusal(ctx);
      if (refusal) {
        expect(refusal).toMatch(/line \d+.*#402.*without macros/s);
        continue;
      }
      exported.push(`${file}, ${id} ${at} ${firmware} ${format}`);
      // The printer may be in either mode when the file starts.
      for (const initial of [true, false]) {
        const alone = pushes(buildExportText({ ...ctx, gcodeLines: FILES[file] }), firmware, initial);
        const primed = alone.length - 2;
        const expected =
          at === 'start' ? [...alone.slice(0, primed), ...OWN[id], ...alone.slice(primed)] : [...alone, ...OWN[id]];
        expect(pushes(buildExportText(ctx), firmware, initial)).toEqual(expected);
      }
    }
  });

  it('still exports the combinations that are right', () => {
    expect(exported).toContain('M82, timelapse_park_shutter end marlin gcode');
    expect(exported).toContain('M83, chamber_heatsoak start klipper gcode');
    expect(exported).toContain('M82, chamber_heatsoak end marlin gcode-macros');
  });

  it('says it cannot join a start macro to a loaded file', () => {
    const gcodeLines = injectMacro(FILES.M82, ['G92 E0', 'G1 E3.0'], 'Mine', 'start');
    for (const format of ['gcode', 'gcode-macros'] as const) {
      expect(exportRefusal(context({ format, gcodeLines, imported: true }))).toMatch(
        /cannot join .*loaded file.*#402.*without macros/s,
      );
    }
  });
});

describe('Studio export refuses a macro that drives over the finished part (#402)', () => {
  it.each(['adaptive_purge_line', 'nozzle_prime_blob'])('%s at the end', (id) => {
    const macro = MACRO_LIBRARY.find((m) => m.id === id)!;
    const lines = macro.generateGcode({}, 'marlin').split('\n');
    expect(movesZ(lines)).toBe(true);
    for (const [imported, program] of [[false, DESIGN], [true, FILES.M82], [true, ['G1 X5 Z20']]] as const) {
      const gcodeLines = injectMacro([...program], lines, macro.name, 'end');
      expect(exportRefusal(context({ format: 'gcode', gcodeLines, imported }))).toMatch(/over the finished part/);
    }
  });
});

describe('Studio export names what set the mode (#402)', () => {
  it('names the header, not a macro that has no E values', () => {
    const soak = MACRO_LIBRARY.find((m) => m.id === 'chamber_heatsoak')!;
    const gcodeLines = injectMacro(DESIGN, soak.generateGcode({}, 'marlin').split('\n'), soak.name, 'start');
    const refusal = exportRefusal(context({ gcodeLines }));
    expect(refusal).toMatch(/with the header,/);
    expect(refusal).not.toMatch(/Heatsoak/);
  });
});

describe('Studio export of the Orca X1C corpus says what is wrong (#402)', () => {
  const corpus = new URL('../../../conformance/slicer-corpus/', import.meta.url);
  const files = readdirSync(corpus).filter((name) => name.includes('bambu-x1c'));

  it.each(files)('%s', (name) => {
    const gcodeLines = readFileSync(new URL(name, corpus), 'utf8').split('\n');
    const refusal = exportRefusal(context({ imported: true, gcodeLines }));
    if (refusal) {
      expect(refusal).toMatch(/before the first mode word/);
      expect(refusal).not.toMatch(/neither/);
    }
    expect(exportRefusal(context({ format: 'gcode', imported: true, gcodeLines }))).toBeNull();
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
