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
const attacks = [
  ['Baseline (no attackers)', {}],
  ['10% wipers, rarest-first', { wipers: 0.1 }],
  ['10% wipers, random carry', { wipers: 0.1, policy: 'random' }],
  ['10% flooders who can afford postage', { flooders: 0.1, stampCost: 0.5 }],
  ['Watchers at 25% of drops, tags released at once', { watched: 0.25 }],
  ['Watchers at 25%, tags released 3 stops later', { watched: 0.25, tagDelay: 3 }],
  ['Watchers at 25%, no tags', { watched: 0.25, tombstones: false }],
  ['A bad day: 20% free, 5% flood, 5% wipe, 25% watched', { freeRiders: 0.2, flooders: 0.05, wipers: 0.05, watched: 0.25, tagDelay: 3 }],
  ['The same bad day, towers linked', { freeRiders: 0.2, flooders: 0.05, wipers: 0.05, watched: 0.25, tagDelay: 3, backhaul: 5 }],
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
const adv = [];
for (const [name, o] of attacks) {
  const rs = seeds.map(seed => S.run({ ...o, seed }));
  adv.push({
    name, opts: o,
    delivered: mean(rs.map(r => r.deliveredPct)),
    min: Math.min(...rs.map(r => r.deliveredPct)),
    max: Math.max(...rs.map(r => r.deliveredPct)),
    junk: mean(rs.map(r => r.junkPct)),
    wipes: mean(rs.map(r => r.wipes)),
    linked: mean(rs.map(r => r.linkedPct)),
    pinned: mean(rs.map(r => r.pinnedPct)),
  });
}
writeFileSync(new URL('./results.json', import.meta.url), JSON.stringify({ policies: out, attacks: adv }, null, 1) + '\n');
console.log('| Scenario | Delivered (5 seeds) | Median ticks | Junk in storage | Evictions | Free riders get / carriers get |');
console.log('|---|---|---|---|---|---|');
for (const r of out) console.log(`| ${r.name} | ${r.delivered.toFixed(1)}% (${r.min.toFixed(0)}–${r.max.toFixed(0)}) | ${r.median.toFixed(0)} | ${r.junk.toFixed(1)}% | ${r.evicted.toFixed(0)} | ${r.freePct == null ? '—' : r.freePct.toFixed(0) + '% / ' + r.carryPct.toFixed(0) + '%'} |`);
console.log('');
console.log('| Attack | Delivered (5 seeds) | Junk in storage | Drops erased | Writer and reader places linked | Pickup pinpointed |');
console.log('|---|---|---|---|---|---|');
for (const r of adv) console.log(`| ${r.name} | ${r.delivered.toFixed(1)}% (${r.min.toFixed(0)}–${r.max.toFixed(0)}) | ${r.junk.toFixed(1)}% | ${r.wipes.toFixed(0)} | ${r.linked.toFixed(1)}% | ${r.pinned.toFixed(1)}% |`);
