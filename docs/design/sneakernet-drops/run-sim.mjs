// Batch run of sim.js: each scenario over five seeds; prints a Markdown table and writes results.json.
// node docs/design/sneakernet-drops/run-sim.mjs
import { createRequire } from 'node:module';
import { writeFileSync } from 'node:fs';
const require = createRequire(import.meta.url);
const S = require('./sim.js');
const scenarios = [
  ['Baseline: scarcity-first carry, stamps, tombstones', {}],
  ['Random carry instead of scarcity-first', { policy: 'random' }],
  ['No tombstones', { tombstones: false }],
  ['Half the couriers free-ride', { freeRiders: 0.5 }],
  ['10% flooders, no stamps', { flooders: 0.1, stamps: false }],
  ['10% flooders, stamps', { flooders: 0.1 }],
  ['Small handhelds (10 slots)', { deviceCap: 10 }],
  ['Towers linked by radio (5/tick)', { backhaul: 5 }],
  ['Half free-ride, towers linked', { freeRiders: 0.5, backhaul: 5 }],
];
const seeds = [1, 2, 3, 4, 5];
const out = [];
const mean = a => a.reduce((x, y) => x + y, 0) / a.length;
for (const [name, o] of scenarios) {
  const rs = seeds.map(seed => S.run({ ...o, seed }));
  const row = {
    name, opts: o,
    delivered: mean(rs.map(r => r.deliveredPct)),
    min: Math.min(...rs.map(r => r.deliveredPct)),
    max: Math.max(...rs.map(r => r.deliveredPct)),
    median: mean(rs.map(r => r.medianLat)),
    junk: mean(rs.map(r => r.junkPct)),
    evicted: mean(rs.map(r => r.evicted)),
    freePct: rs[0].byRole.free ? mean(rs.map(r => r.byRole.free.pct)) : null,
    carryPct: mean(rs.map(r => r.byRole.carry.pct)),
  };
  out.push(row);
}
writeFileSync(new URL('./results.json', import.meta.url), JSON.stringify(out, null, 1) + '\n');
console.log('| Scenario | Delivered (5 seeds) | Median ticks | Junk in storage | Evictions | Free riders get / carriers get |');
console.log('|---|---|---|---|---|---|');
for (const r of out) console.log(`| ${r.name} | ${r.delivered.toFixed(1)}% (${r.min.toFixed(0)}–${r.max.toFixed(0)}) | ${r.median.toFixed(0)} | ${r.junk.toFixed(1)}% | ${r.evicted.toFixed(0)} | ${r.freePct == null ? '—' : r.freePct.toFixed(0) + '% / ' + r.carryPct.toFixed(0) + '%'} |`);
