// Programs that change lists, maps and records in place while a second name may
// point to the same one. JavaScript shares them. A compiled target must show the
// same result or refuse the program.
import { Random, times } from "./random.mjs";

const LIST = "List<Int>", ROWS = "List<List<Int>>", MAP = "Map<Int>", LISTS = "Map<List<Int>>", BOX = "Box", BOXES = "List<Box>";
const SMALL = {
  [LIST]: "[1]", [ROWS]: "[[1], [2]]", [MAP]: '{"a": 1}', [LISTS]: '{"a": [1]}',
  [BOX]: 'Box(n: 1, xs: [1], m: {"a": 1})', [BOXES]: '[Box(n: 1, xs: [1], m: {"a": 1})]',
};
const HELPERS = `fn same(xs: List<Int>) -> List<Int> { xs }
fn pick(c: Bool, a: List<Int>, b: List<Int>) -> List<Int> { if c { a } else { b } }
fn twice(xs: List<Int>) -> List<List<Int>> { [xs, xs] }
fn grow(xs: List<Int>, n: Int) -> List<Int> {
  let mut out: List<Int> = []
  for x in xs { out.push(x) }
  out.push(n)
  out
}
fn rows(n: Int) -> List<List<Int>> {
  let mut out: List<List<Int>> = []
  let mut row: List<Int> = []
  for i in 0..n {
    row.push(i)
    if row.len() == 2 {
      out.push(row)
      row = []
    }
  }
  out
}
`;
const RECORDS = `model Box { n: Int, xs: List<Int>, m: Map<Int> }
fn wrap(xs: List<Int>) -> Box { Box(n: 1, xs: xs, m: {"z": 1}) }
`;

export class Places {
  /** `lists` keeps to lists and lists of lists, which every target has. */
  constructor(seed, lists = false) {
    this.random = new Random(seed * 3 + 7);
    this.lists = lists;
    this.names = 0;
    this.depth = 0;
    this.scope = [];
  }
  name() { return `v${++this.names}`; }
  known(type, changes = false) {
    const names = this.scope.filter(item => item.type === type && (item.changes || !changes));
    return names.length ? this.random.pick(names).name : null;
  }
  types() { return this.lists ? [LIST, ROWS] : [LIST, ROWS, MAP, LISTS, BOX, BOXES]; }
  number() {
    const list = this.known(LIST), number = this.known("Int"), map = this.known(MAP);
    return this.random.one(
      () => list ? `${list}.len()` : "2", () => number ?? "3", () => map ? `${map}.len()` : "4",
      () => `${this.random.int(0, 9)}`, () => `${this.random.int(0, 9)}`);
  }
  key() { return this.random.one(() => '"a"', () => '"b"', () => '"2"', () => '"10"', () => `"k{${this.number()}}"`); }

  value(type, depth = 0) {
    const r = this.random, name = this.known(type), of = kind => this.value(kind, depth + 1);
    if (name && r.chance(0.45)) return name;
    if (depth > 2) return SMALL[type];
    const box = this.known(BOX), rows = this.known(ROWS);
    const entries = (keys, make) => `{${r.some(keys, r.int(1, 3)).map(key => `"${key}": ${make()}`).join(", ")}}`;
    switch (type) {
      case LIST: {
        const plain = () => `[${times(r.int(1, 3), () => this.number()).join(", ")}]`;
        return r.one(plain, plain,
          () => box ? `${box}.xs` : plain(),
          () => rows ? `(if ${rows}.len() > 0 { ${rows}[0] } else { [7] })` : plain(),
          () => `same(${of(LIST)})`,
          () => `pick(${this.number()} > 3, ${of(LIST)}, ${of(LIST)})`,
          () => `grow(${of(LIST)}, ${this.number()})`,
          ...(this.lists ? [] : [() => `${of(LIST)}.concat(${of(LIST)})`, () => `${of(LIST)}.map((q) => q + 1)`, () => `${of(LIST)}.take(2)`, () => `${of(ROWS)}.flat()`]));
      }
      case ROWS: {
        const plain = () => `[${times(r.int(1, 2), () => of(LIST)).join(", ")}]`;
        return r.one(plain, plain, () => `twice(${of(LIST)})`, () => `rows(${this.number()})`,
          ...(this.lists ? [] : [() => `${of(ROWS)}.reverse()`, () => `${of(ROWS)}.filter((q) => q.len() > 1)`, () => `${of(ROWS)}.slice(1)`,
            () => `${of(ROWS)}.flat_map((q) => [q, q])`, () => `${of(ROWS)}.map((q) => { let w = q\n w })`]));
      }
      case MAP: return box && r.chance(0.2) ? `${box}.m` : entries(["a", "b", "2", "10"], () => this.number());
      case LISTS: return entries(["a", "b", "2"], () => of(LIST));
      case BOX:
        if (box && r.chance(0.2)) return `${box}.with(n: ${this.number()})`;
        if (r.chance(0.2)) return `wrap(${of(LIST)})`;
        return `Box(n: ${this.number()}, xs: ${of(LIST)}, m: ${of(MAP)})`;
      default: return `[${times(r.int(1, 2), () => of(BOX)).join(", ")}]`;
    }
  }

  /** A value for a name that changes: it cannot take over a name that does not. */
  fresh(type) {
    const value = this.value(type), owner = this.scope.find(item => item.name === value);
    return owner && !owner.changes ? SMALL[type] : value;
  }

  statement(indent) {
    const r = this.random, pad = "  ".repeat(indent);
    const change = (type, ...makes) => {
      const name = this.known(type, true);
      return name ? [pad + r.one(...makes.map(make => () => make(name)))] : [];
    };
    const inside = (names, count) => {
      const kept = [...this.scope];
      this.depth++;
      this.scope.push(...names);
      const lines = times(count, () => this.statement(indent + 1)).flat();
      this.scope = kept;
      this.depth--;
      return lines;
    };
    const choices = [
      ...times(4, () => () => {
        const type = r.pick(this.types()), changes = r.chance(0.8), value = changes ? this.fresh(type) : this.value(type);
        const name = this.name();
        this.scope.push({ name, type, changes });
        return [`${pad}let ${changes ? "mut " : ""}${name}: ${type} = ${value}`];
      }),
      () => { const type = r.pick(this.types()); return change(type, name => `${name} = ${this.fresh(type)}`); },
      () => change(LIST, name => `${name}.push(${this.number()})`),
      () => change(LIST, name => `if ${name}.len() > 1 { ${name}[1] ${r.pick(["=", "+=", "*="])} ${this.number()} }`),
      () => change(ROWS, name => `${name}.push(${this.fresh(LIST)})`),
      () => change(ROWS, name => `if ${name}.len() > 0 { ${name}[0].push(${this.number()}) }`),
      () => change(ROWS, name => `if ${name}.len() > 1 { ${name}[1] = ${this.fresh(LIST)} }`),
      () => {
        const rows = this.known(ROWS), item = this.name();
        return rows ? [`${pad}for ${item} in ${rows} {`, `${pad}  print(${item})`, `${pad}}`] : [];
      },
      ...times(this.depth < 2 ? 2 : 0, () => () => {
        const index = this.name(), body = inside([{ name: index, type: "Int", changes: false }], r.int(1, 4));
        return body.length ? [`${pad}for ${index} in 0..${r.int(1, 3)} {`, ...body, `${pad}}`] : [];
      }),
      ...times(this.depth < 2 ? 1 : 0, () => () =>
        [`${pad}if ${this.number()} > 4 {`, ...inside([], r.int(1, 3)), `${pad}} else {`, ...inside([], r.int(1, 2)), `${pad}}`]),
      () => this.scope.length ? [`${pad}print(${r.pick(this.scope).name})`] : [],
    ];
    if (!this.lists) choices.push(
      () => change(MAP, name => `${name}[${this.key()}] = ${this.number()}`),
      () => change(MAP, name => `${name}.remove(${this.key()})`),
      () => change(LISTS, name => `${name}[${this.key()}] = ${this.fresh(LIST)}`),
      () => change(LISTS, name => `if ${name}.has("a") { ${name}["a"].push(${this.number()}) }`),
      () => change(BOX, name => `${name}.xs.push(${this.number()})`, name => `${name}.n = ${this.number()}`,
        name => `${name}.m[${this.key()}] = ${this.number()}`, name => `${name}.xs = ${this.fresh(LIST)}`),
      () => change(BOXES, name => `${name}[0].n = ${this.number()}`, name => `${name}[0].xs.push(${this.number()})`,
        name => `${name}.push(${this.fresh(BOX)})`),
    );
    return r.pick(choices)();
  }
  program() {
    const body = times(this.random.int(6, 21), () => this.statement(1)).flat();
    const end = this.scope.map(item => `  print(${item.name})`);
    return `${this.lists ? "" : RECORDS}${HELPERS}fn main() {\n${[...body, ...end].join("\n")}\n}\n`;
  }
}
