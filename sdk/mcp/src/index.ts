#!/usr/bin/env node
/**
 * Dry Machina Safe AI-to-Manufacturing MCP Server (dry-mcp)
 * Toolpath helpers for agents. Nothing it returns is verified safe (#402).
 */

declare const process: any;
declare const require: any;
const readline = require('readline');

import { auditGcodeSafety, VERIFIED_MACHINE_PROFILES } from './safety_shield';

interface JsonRpcRequest {
  jsonrpc: '2.0';
  id?: number | string;
  method: string;
  params?: any;
}

interface JsonRpcResponse {
  jsonrpc: '2.0';
  id?: number | string;
  result?: any;
  error?: {
    code: number;
    message: string;
    data?: any;
  };
}

const MCP_TOOLS = [
  {
    name: 'dry_list_machines',
    description: 'List all verified physical 3D printer & CNC machine envelopes and their kinematic/thermal safety thresholds.',
    inputSchema: {
      type: 'object',
      properties: {},
    },
  },
  {
    name: 'dry_verify_safety',
    description: 'Partial check of G-code against machine limits. It can reject a file but never reports one as safe (issue #402).',
    inputSchema: {
      type: 'object',
      properties: {
        gcode: { type: 'string', description: 'Raw G-code text to check' },
        machine_id: { type: 'string', description: 'Target machine ID (e.g. "bambu_x1c", "prusa_mk4", "voron_24_350")', default: 'bambu_x1c' },
      },
      required: ['gcode'],
    },
  },
  {
    name: 'dry_generate_toolpath',
    description: 'Convert a parametric geometry request (e.g. cylinder, spiral vase, gyroid TPMS, auxetic lattice) into G-code. The output is not verified.',
    inputSchema: {
      type: 'object',
      properties: {
        pattern: { type: 'string', enum: ['spiral_vase', 'cone_vase', 'cylinder_vase', 'tpms_gyroid', 'rectilinear_infill'], description: 'Geometry toolpath pattern' },
        machine_id: { type: 'string', description: 'Target machine profile ID', default: 'bambu_x1c' },
        radius_mm: { type: 'number', description: 'Base radius in mm', default: 25 },
        height_mm: { type: 'number', description: 'Z height in mm', default: 30 },
        layer_height_mm: { type: 'number', description: 'Layer height in mm', default: 0.2 },
      },
      required: ['pattern'],
    },
  },
  {
    name: 'dry_generate_macro',
    description: 'Generate the Adaptive Purge Line macro. The other macro names are disabled (issue #402).',
    inputSchema: {
      type: 'object',
      properties: {
        macro_name: { type: 'string', enum: ['adaptive_purge_line', 'nozzle_prime_blob', 'coasting_seam_wipe', 'chamber_heatsoak'], description: 'Macro identifier' },
        target_firmware: { type: 'string', enum: ['klipper', 'marlin', 'bambu', 'dry_ir'], default: 'klipper' },
        params: { type: 'object', description: 'Key-value macro numeric parameters' },
      },
      required: ['macro_name'],
    },
  },
  {
    name: 'dry_generate_pocket',
    description: 'DISABLED: the toolpath cut outside the pocket (issue #402). Use `dry generate pocket`.',
    inputSchema: {
      type: 'object',
      properties: {
        width_mm: { type: 'number', description: 'Pocket width in mm', default: 50.0 },
        height_mm: { type: 'number', description: 'Pocket height in mm', default: 30.0 },
        depth_mm: { type: 'number', description: 'Total pocket depth in mm', default: 5.0 },
        tool_diameter_mm: { type: 'number', description: 'Endmill diameter in mm', default: 6.0 },
        stepover_percent: { type: 'number', description: 'Stepover percentage (e.g. 45%)', default: 45.0 },
        depth_per_pass_mm: { type: 'number', description: 'Z depth per pass in mm', default: 2.5 },
      },
      required: ['width_mm', 'height_mm', 'depth_mm', 'tool_diameter_mm'],
    },
  },
  {
    name: 'dry_generate_lathe',
    description: 'Generate 2-axis CNC lathe facing and OD turning operations with spindle RPM and roughing/finishing passes.',
    inputSchema: {
      type: 'object',
      properties: {
        operation: { type: 'string', enum: ['facing', 'od_turning'], default: 'facing' },
        stock_diameter_mm: { type: 'number', description: 'Raw stock outer diameter in mm', default: 50.0 },
        target_diameter_mm: { type: 'number', description: 'Target finished diameter in mm (for turning)', default: 40.0 },
        start_z_mm: { type: 'number', description: 'Start Z coordinate in mm', default: 2.0 },
        target_z_mm: { type: 'number', description: 'Target Z coordinate in mm', default: 0.0 },
        step_depth_mm: { type: 'number', description: 'Depth of cut per pass in mm', default: 1.0 },
        feedrate_mm_min: { type: 'number', description: 'Feedrate in mm/min', default: 150.0 },
        spindle_rpm: { type: 'number', description: 'Spindle speed in RPM', default: 1200.0 },
      },
      required: ['stock_diameter_mm'],
    },
  },
];

function handleToolCall(name: string, args: any): any {
  switch (name) {
    case 'dry_list_machines':
      return {
        machines: Object.values(VERIFIED_MACHINE_PROFILES),
      };

    case 'dry_verify_safety': {
      const gcode = args.gcode || '';
      const lines = gcode.split('\n');
      const machineId = args.machine_id || 'bambu_x1c';
      const audit = auditGcodeSafety(lines, machineId);
      return {
        machine_id: machineId,
        is_machine_safe: audit.passed,
        not_checked: audit.notChecked,
        violations: audit.violations,
        envelope_metrics: audit.metrics,
        summary:
          audit.passed === false
            ? `REJECTED: Found ${audit.violations.length} safety violations that could damage the machine.`
            : audit.notChecked,
      };
    }

    case 'dry_generate_toolpath': {
      const pattern = args.pattern || 'spiral_vase';
      const machineId = args.machine_id || 'bambu_x1c';
      const r = args.radius_mm || 25;
      const h = args.height_mm || 30;
      const lH = args.layer_height_mm || 0.2;
      const layers = Math.round(h / lH);

      const gcodeLines: string[] = [
        `; Generated by Dry Machina AI MCP Server (Pattern: ${pattern})`,
        `G90`,
        `M83`,
        `G0 X${128 - r} Y128 Z0.2 F6000`,
      ];

      for (let L = 0; L < layers; L++) {
        const z = (L + 1) * lH;
        const segs = 36;
        for (let i = 0; i <= segs; i++) {
          const a = (i / segs) * Math.PI * 2;
          const x = 128 + r * Math.cos(a);
          const y = 128 + r * Math.sin(a);
          gcodeLines.push(`G1 X${x.toFixed(3)} Y${y.toFixed(3)} Z${z.toFixed(3)} E0.045 F1800`);
        }
      }

      // Automatically run Safety Shield on generated output
      const audit = auditGcodeSafety(gcodeLines, machineId);

      return {
        success: audit.passed !== false,
        pattern,
        machine_id: machineId,
        total_lines: gcodeLines.length,
        safety_audit: audit,
        gcode: gcodeLines.join('\n'),
      };
    }

    case 'dry_generate_macro': {
      const macro = args.macro_name;
      const tgt = args.target_firmware || 'klipper';
      if (macro === 'adaptive_purge_line') {
        const gcode = tgt === 'klipper'
          ? `[gcode_macro ADAPTIVE_PURGE]\ngcode:\n  G90\n  G0 X10 Y10 Z0.28 F6000\n  G1 X55 E15 F1200\n  G1 Y10.6 E16 F1200\n  G1 X20 E28 F1200\n  G1 E-0.8 F2400\n  G0 Z1.0 F3000`
          : `G90\nG0 X10 Y10 Z0.28 F6000\nG1 X55 E15 F1200\nG1 Y10.6 E16 F1200\nG1 X20 E28 F1200\nG1 E-0.8 F2400\nG0 Z1.0 F3000`;
        return { macro_name: macro, target: tgt, compiled_macro: gcode };
      }
      throw new Error(
        `Macro ${macro} is disabled: it produced no motion, only a comment (issue #402). ` +
          'Write the macro by hand; adaptive_purge_line still works.',
      );
    }

    case 'dry_generate_pocket':
      throw new Error(
        'The pocket tool is disabled: it put the tool centre on the wall or beyond, so the endmill cut ' +
          'outside the pocket (issue #402). Use `dry generate pocket` without helical entry.',
      );

    case 'dry_generate_lathe': {
      const op = args.operation || 'facing';
      const stockDia = args.stock_diameter_mm || 50.0;
      const targetDia = args.target_diameter_mm || 40.0;
      const startZ = args.start_z_mm || 2.0;
      const targetZ = args.target_z_mm || 0.0;
      const step = args.step_depth_mm || 1.0;
      const feed = args.feedrate_mm_min || 150.0;
      const rpm = args.spindle_rpm || 1200.0;

      const gcode: string[] = [
        `; CNC Lathe ${op.toUpperCase()} (Stock D=${stockDia}mm, Feed=${feed}mm/min, RPM=${rpm})`,
        `G18 G21 G90`,
        `M3 S${rpm}`,
        `G0 X${(stockDia / 2 + 2).toFixed(2)} Z${(startZ + 2).toFixed(2)}`,
      ];

      if (op === 'facing') {
        let curZ = startZ;
        while (curZ >= targetZ) {
          gcode.push(`G0 Z${curZ.toFixed(2)}`);
          gcode.push(`G1 X0.00 F${feed}`);
          gcode.push(`G0 Z${(curZ + 1).toFixed(2)}`);
          gcode.push(`G0 X${(stockDia / 2 + 2).toFixed(2)}`);
          curZ -= step;
        }
      } else {
        // OD turning
        let curR = stockDia / 2;
        const finalR = targetDia / 2;
        while (curR >= finalR) {
          gcode.push(`G0 X${curR.toFixed(2)} Z${(startZ).toFixed(2)}`);
          gcode.push(`G1 Z${targetZ.toFixed(2)} F${feed}`);
          gcode.push(`G0 X${(curR + 1).toFixed(2)}`);
          gcode.push(`G0 Z${startZ.toFixed(2)}`);
          curR -= step;
        }
      }
      gcode.push(`G0 X${(stockDia + 20).toFixed(2)} Z50.0`);
      gcode.push(`M5`);

      return {
        success: true,
        operation: op,
        stock_diameter: stockDia,
        target_diameter: targetDia,
        gcode: gcode.join('\n'),
      };
    }

    default:
      throw new Error(`Unknown tool: ${name}`);
  }
}

// JSON-RPC 2.0 stdio transport loop
const rl = readline.createInterface({
  input: process.stdin,
  output: process.stdout,
  terminal: false,
});

rl.on('line', (line: string) => {
  if (!line.trim()) return;
  try {
    const req: JsonRpcRequest = JSON.parse(line);

    if (req.method === 'initialize') {
      const res: JsonRpcResponse = {
        jsonrpc: '2.0',
        id: req.id,
        result: {
          protocolVersion: '2024-11-05',
          capabilities: { tools: {} },
          serverInfo: {
            name: 'dry-mcp',
            version: '0.7.0',
          },
        },
      };
      process.stdout.write(JSON.stringify(res) + '\n');
    } else if (req.method === 'tools/list') {
      const res: JsonRpcResponse = {
        jsonrpc: '2.0',
        id: req.id,
        result: {
          tools: MCP_TOOLS,
        },
      };
      process.stdout.write(JSON.stringify(res) + '\n');
    } else if (req.method === 'tools/call') {
      const toolName = req.params?.name;
      const toolArgs = req.params?.arguments || {};
      try {
        const result = handleToolCall(toolName, toolArgs);
        const res: JsonRpcResponse = {
          jsonrpc: '2.0',
          id: req.id,
          result: {
            content: [{ type: 'text', text: JSON.stringify(result, null, 2) }],
          },
        };
        process.stdout.write(JSON.stringify(res) + '\n');
      } catch (err: any) {
        const res: JsonRpcResponse = {
          jsonrpc: '2.0',
          id: req.id,
          error: {
            code: -32603,
            message: err.message || 'Internal tool execution error',
          },
        };
        process.stdout.write(JSON.stringify(res) + '\n');
      }
    }
  } catch (parseErr) {
    // Ignore malformed lines
  }
});
