// Runs one onCircular call of the post outside Fusion, with stubs for the few things it uses.
// Usage: node post_harness.js '{"start":{..},"arc":[clockwise,cx,cy,cz,x,y,z,feed],"plane":0,"helical":false}'
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const call = JSON.parse(process.argv[2]);
const lines = [];
const context = {
  PLANE_XY: 0, PLANE_ZX: 1, PLANE_YZ: 2, MM: 1, CAPABILITY_MILLING: 1, CAPABILITY_JET: 2,
  spatial: (value) => value,
  setCodePage: () => {},
  createFormat: (options) => ({ format: (value) => value.toFixed(options.decimals) }),
  writeln: (line) => lines.push(line),
  getCurrentPosition: () => call.start,
  getCircularPlane: () => call.plane,
  isHelical: () => call.helical,
  localize: (text) => text,
  error: (message) => { throw new Error(message); },
};
vm.createContext(context);
vm.runInContext(fs.readFileSync(path.join(__dirname, 'dry_fusion_postprocessor.cps'), 'utf8'), context);
let failure = null;
try {
  context.onCircular(...call.arc);
} catch (err) {
  failure = err.message;
}
console.log(JSON.stringify({ lines, error: failure }));
