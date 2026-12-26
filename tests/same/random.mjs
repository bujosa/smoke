// Random choices that repeat for the same seed, so a failure can be run again.
export class Random {
  constructor(seed) { this.state = (seed * 2654435761 + 1013904223) >>> 0; }
  next() {
    this.state = (this.state + 0x6d2b79f5) >>> 0;
    let t = this.state;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  }
  chance(p) { return this.next() < p; }
  /** A whole number from `low` to `high`, both included. */
  int(low, high) { return low + Math.floor(this.next() * (high - low + 1)); }
  pick(list) { return list[Math.floor(this.next() * list.length)]; }
  some(list, count) {
    const rest = [...list], out = [];
    while (out.length < count && rest.length) out.push(...rest.splice(Math.floor(this.next() * rest.length), 1));
    return out;
  }
  /** Runs one of the functions. Only the chosen one is called. */
  one(...choices) { return this.pick(choices)(); }
}
export const times = (count, make) => Array.from({ length: count }, (_, index) => make(index));
