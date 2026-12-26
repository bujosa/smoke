// Programs made of random functions. Every expression has a known type, so the
// programs are valid; what they print is compared between targets.
//   level 0  numbers and conditions
//   level 1  texts and lists too
//   level 2  records, enums, maps, options and results too
import { Random, times } from "./random.mjs";

const TYPES = `model P {
  x: Int
  y: Float
  s: String
}
model Q {
  p: P
  tags: List<String>
  o: Option<Int>
}
enum E {
  A
  B(Int)
  C(String)
}
enum U {
  Red
  Green
  Blue
}
fn half(n: Int) -> Result<Int, String> {
  if n % 2 == 0 { ok(floor(n / 2)) } else { err("odd {n}") }
}
fn even(n: Int) -> Option<Int> {
  if n % 2 == 0 { some(n) } else { none }
}
`;
const RICH = ["P", "Q", "E", "U", "Map<String, Int>", "Option<Int>", "Result<Int, String>", "List<P>", "List<String>", "List<Float>"];
const PLAIN = ["Int", "Float", "Bool", "String"];
const NUMBERS = ["0", "1", "2", "3", "5", "7", "10", "16", "64", "100", "255", "997", "4095", "4096", "65536", "1000003"];

export class Expressions {
  constructor(seed, level) {
    this.random = new Random(seed * 3 + level);
    this.level = level;
    this.names = 0;
    this.functions = [];
  }
  name(prefix = "v") { return `${prefix}${++this.names}`; }
  known(scope, type, changes = false) {
    const names = Object.keys(scope).filter(name => scope[name].type === type && (scope[name].changes || !changes));
    return names.length ? this.random.pick(names) : null;
  }
  types() {
    return ["Int", "Int", "Float", "Bool", ...(this.level ? ["String", "List<Int>"] : []), ...(this.level > 1 ? RICH : [])];
  }

  value(type, scope, depth) {
    const r = this.random, of = (kind, less = 1) => this.value(kind, scope, depth - less);
    if (this.level > 1) {
      const name = this.known(scope, type);
      if (name && r.chance(depth <= 0 ? 0.75 : 0.15)) return name;
      if (RICH.includes(type)) return this.rich(type, scope, depth, of);
      if (depth > 0 && r.chance(0.35)) return this.fromRich(type, scope, of);
    }
    if (depth <= 0 || r.chance(0.15)) {
      const name = this.known(scope, type);
      if (name && r.chance(0.75)) return name;
      switch (type) {
        case "Int": return r.pick(NUMBERS);
        case "Float": return r.pick(["0.0", "0.5", "1.0", "1.5", "2.25", "3.7", "10.0", "0.1", "100.25"]);
        case "Bool": return r.pick(["true", "false"]);
        case "String": return r.pick(['"a"', '"hola"', '""', '"ñandú 🎉"', '"x y,z"']);
        case "List<Int>": return `[${times(r.int(1, 4), () => this.value("Int", scope, 0)).join(", ")}]`;
      }
    }
    const calls = this.functions.filter(fn => fn.returns === type);
    if (calls.length && r.chance(0.2)) {
      const fn = r.pick(calls);
      return `${fn.name}(${fn.params.map(param => of(param)).join(", ")})`;
    }
    if (r.chance(0.12)) return `(if ${of("Bool")} { ${of(type)} } else { ${of(type)} })`;
    return this.plain(type, scope, of);
  }

  plain(type, scope, of) {
    const r = this.random, x = this.name("x");
    if (type === "Int") {
      const choices = [
        () => `(${of("Int")} + ${of("Int")})`,
        () => `(${of("Int")} + ${of("Int")})`,
        () => `(${of("Int")} - ${of("Int")})`,
        () => `((${of("Int")} % 9973) * (${of("Int")} % 9973))`,
        () => `(${of("Int")} % ${r.pick([2, 3, 7, 8, 10, 64, 97, 1000, 1024])})`,
        () => `(${of("Int")} % (abs(${of("Int")}) % 50 + 1))`,
        () => `abs(${of("Int")})`,
        () => `(-${of("Int")})`,
        () => `floor((${of("Int")} % 100000) / ${r.pick([2, 3, 4, 7, 10])})`,
        () => `ceil((${of("Int")} % 1000) / ${r.pick([3, 7, 9])})`,
        () => `${r.pick(["min", "max"])}(${of("Int")}, ${of("Int")})`,
      ];
      if (this.level) choices.push(
        () => `${of("String")}.len()`,
        () => `${of("List<Int>")}.len()`,
        () => `${of("List<Int>")}.reduce(0, (a, b) => (a + b) % 100003)`,
      );
      return r.one(...choices);
    }
    if (type === "Float") return r.one(
      () => `(${of("Float")} ${r.pick(["+", "-"])} ${of("Float")})`,
      () => `(${of("Float")} * ${of("Float")})`,
      () => `(${of("Float")} / ${of("Float")})`,
      () => `(${of("Int")} / ${of("Int")})`,
      () => `(${of("Int")} ${r.pick(["+", "-", "*"])} ${of("Float")})`,
      () => `math.sqrt(abs(${of("Float")}))`,
      () => `(${of("Int")} * 1.0)`,
      () => `abs(${of("Float")})`,
      () => `${r.pick(["min", "max"])}(${of(r.pick(["Float", "Int"]))}, ${of("Float")})`,
    );
    if (type === "Bool") {
      const compare = ["<", "<=", ">", ">=", "==", "!="];
      const choices = [
        () => `(${of("Int")} ${r.pick(compare)} ${of("Int")})`,
        () => `(${of("Float")} ${r.pick(compare)} ${of("Float")})`,
        () => `(${of("Bool")} && ${of("Bool")})`,
        () => `(${of("Bool")} || ${of("Bool")})`,
        () => `(!${of("Bool")})`,
        () => `((${of("Int")} % ${r.pick([2, 3, 4, 5, 8])}) ${r.pick(["==", "!="])} 0)`,
      ];
      if (this.level) choices.push(
        () => `(${of("String")} == ${of("String")})`,
        () => `${of("String")}.contains(${of("String")})`,
        () => `${of("List<Int>")}.contains(${of("Int")})`,
      );
      return r.one(...choices);
    }
    if (type === "String") return r.one(
      () => `(${of("String")} + ${of("String")})`,
      () => `(${of("String")} + ${of("Int")})`,
      () => `${of("String")}.to_upper()`,
      () => `${of("String")}.trim()`,
      () => {
        const names = ["Int", "Float", "Bool", "String", "List<Int>"].map(kind => this.known(scope, kind)).filter(Boolean);
        return `"<${names.map(name => `{${name}}`).join(" ")}>"`;
      },
    );
    return r.one(
      () => `${of(type)}.map(${x} => (${x} * 3 + ${of("Int")}) % 1000)`,
      () => `${of(type)}.filter(${x} => ${x} % ${r.pick([2, 3, 5])} == ${r.pick([0, 1])})`,
      () => `${of(type)}.take(${of("Int")} % 5)`,
      () => `${of(type)}.skip(${of("Int")} % 5)`,
      () => `${of(type)}.reverse()`,
      () => `${of(type)}.sorted()`,
      ...(this.level > 1 ? [
        () => `${of(type)}.slice(${of("Int")} % 4)`,
        () => `${of(type)}.map((${x}) => { let y${x} = ${x} % 7 ; if y${x} > 3 { return ${of("Int")} % 100 } ; y${x} })`.replaceAll(" ; ", "\n"),
        () => `[${of(type)}, ${of(type)}].flat()`,
      ] : []),
    );
  }

  rich(type, scope, depth, of) {
    const r = this.random, x = this.name("x");
    const list = kind => `[${times(r.int(1, 3), () => of(kind)).join(", ")}]`;
    if (depth > 0 && r.chance(0.1)) return `(if ${of("Bool")} { ${of(type)} } else { ${of(type)} })`;
    switch (type) {
      case "P":
        if (depth > 0 && r.chance(0.3)) return `${of("P")}.with(${r.one(() => `x: ${of("Int")}`, () => `s: ${of("String")}`, () => `y: ${of("Float")}`)})`;
        return `P(x: ${of("Int")}, y: ${of("Float")}, s: ${of("String")})`;
      case "Q": return `Q(p: ${of("P")}, tags: ${of("List<String>")}, o: ${of("Option<Int>")})`;
      case "E": return r.one(() => "E.A", () => `E.B(${of("Int")})`, () => `E.C(${of("String")})`);
      case "U": return r.pick(["U.Red", "U.Green", "U.Blue"]);
      case "Map<String, Int>": return `{${r.some(["a", "b", "10", "9", "z z", "ñ"], r.int(1, 4)).map(key => `"${key}": ${of("Int")}`).join(", ")}}`;
      case "Option<Int>": return r.one(
        () => `some(${of("Int")})`, () => `even(${of("Int")})`,
        () => `${of("Map<String, Int>")}.get("${r.pick(["a", "b", "10"])}")`,
        () => `${of("List<Int>")}.first()`, () => `${of("List<Int>")}.last()`);
      case "Result<Int, String>": return `half(${of("Int")})`;
      case "List<P>": return depth <= 0 || r.chance(0.6) ? list("P") : r.one(
        () => `${of(type)}.filter(${x} => ${x}.x % 2 == 0)`, () => `${of(type)}.map(${x} => ${x}.with(x: ${x}.x + 1))`,
        () => `${of(type)}.reverse()`, () => `${of(type)}.take(2)`);
      case "List<String>": return depth <= 0 || r.chance(0.6) ? list("String") : r.one(
        () => `${of("List<Int>")}.map(${x} => "n{${x}}")`, () => `${of("List<P>")}.map(${x} => ${x}.s)`,
        () => `${of(type)}.sorted()`, () => `${of(type)}.unique()`,
        () => `${of("Map<String, Int>")}.keys()`, () => `${of(type)}.concat(${of(type)})`,
        () => `${of("String")}.split("${r.pick([" ", ",", "a"])}")`, () => `${of("String")}.chars()`,
        () => `${of(type)}.flat_map(${x} => ${x}.split(" "))`, () => `${of(type)}.slice(${r.int(-2, 2)})`);
      default: return depth <= 0 || r.chance(0.6) ? list("Float") : r.one(
        () => `${of("List<Int>")}.map(${x} => ${x} / 3)`, () => `${of(type)}.sorted()`, () => `${of("List<P>")}.map(${x} => ${x}.y)`);
    }
  }

  /** A plain value taken out of a record, enum, map, option or result. */
  fromRich(type, scope, of) {
    const r = this.random, x = this.name("x"), same = kind => `(${of(kind)} == ${of(kind)})`;
    switch (type) {
      case "Int": return r.one(
        () => `${of("P")}.x`, () => `${of("Q")}.p.x`, () => `${of("Q")}.tags.len()`,
        () => `${of("Option<Int>")}.unwrap_or(${of("Int")})`, () => `${of("Result<Int, String>")}.unwrap_or(${of("Int")})`,
        () => `${of("Map<String, Int>")}.len()`, () => `${of("List<P>")}.len()`, () => `${of("List<Int>")}.sum()`,
        () => `${of("List<Int>")}.index_of(${of("Int")})`, () => `${of("String")}.index_of(${of("String")})`,
        () => `(match ${of("E")} { E.A => ${of("Int")}, E.B(${x}) => ${x}, E.C(${x}) => ${x}.len() })`,
        () => `(match ${of("Option<Int>")} { some(${x}) => ${x}, none => ${of("Int")} })`,
        () => `(match ${of("U")} { U.Red => 1, U.Green => 2, U.Blue => 3 })`,
        () => `(match ${of("Result<Int, String>")} { ok(${x}) => ${x}, err(${x}) => ${x}.len() })`,
        () => `"${r.pick(["12", "x", "-7", " 5", "3.5", "007", ""])}".parse_int().unwrap_or(${of("Int")})`,
        () => `${of("List<String>")}.find_index(${x} => ${x}.len() > ${r.int(0, 3)})`);
      case "Float": return r.one(() => `${of("P")}.y`, () => `${of("List<Float>")}.first().unwrap_or(0.5)`, () => `${of("List<Float>")}.sum()`,
        () => `"${r.pick(["1.5", "x", "2", "1e3", ".5", "0x1F"])}".parse_float().unwrap_or(${of("Float")})`);
      case "Bool": return r.one(
        () => same("P"), () => same("E"), () => same("U"), () => same("Option<Int>"), () => same("List<Int>"),
        () => `${of("Option<Int>")}.is_some()`, () => `${of("Result<Int, String>")}.is_err()`,
        () => `${of("Map<String, Int>")}.has("${r.pick(["a", "b", "10"])}")`, () => `${of("List<P>")}.contains(${of("P")})`,
        () => `${of("List<Int>")}.any(${x} => ${x} > 3)`, () => `${of("List<Int>")}.all(${x} => ${x} > 3)`,
        () => `(${of("String")} < ${of("String")})`);
      case "String": return r.one(
        () => `${of("P")}.s`, () => `${of("List<String>")}.join("-")`, () => `${of("U")}.to_string()`,
        () => `${of("Float")}.to_fixed(${r.int(0, 3)})`, () => `"{${this.known(scope, r.pick(RICH)) ?? "1"}}"`,
        () => `${of("String")}.replace(" ", "-")`, () => `${of("String")}.pad_start(${r.int(0, 6)}, "-")`, () => `${of("Int")}.to_string()`,
        () => `${of("String")}.slice(${r.int(-3, 2)}, ${r.int(-1, 4)})`, () => `${of("String")}.repeat(${r.int(-1, 3)})`);
      default: return this.plain(type, scope, of);
    }
  }

  /** A value for a name that changes: it cannot take over a name that does not. */
  fresh(type, scope) {
    for (;;) {
      const value = this.value(type, scope, 3);
      if (!scope[value] || scope[value].changes || PLAIN.includes(type)) return value;
    }
  }

  block(outer, depth, indent, returns, inLoop) {
    const r = this.random, scope = { ...outer }, lines = [], pad = "  ".repeat(indent);
    const inside = (extra, loop) => this.block({ ...scope, ...extra }, depth - 1, indent + 1, returns, loop);
    for (let count = r.int(1, 4); count > 0; count--) {
      const kind = r.int(0, 12), type = r.pick(this.types());
      if (kind <= 2) {
        const name = this.name(), changes = r.chance(0.6), written = r.chance(0.3);
        let value = changes ? this.fresh(type, scope) : this.value(type, scope, 3);
        if (type === "Int") value += " % 1000003";
        if (written && type === "Float" && r.chance(0.3)) value = this.value("Int", scope, 2);
        lines.push(`${pad}let ${changes ? "mut " : ""}${name}${written ? `: ${type}` : ""} = ${value}`);
        scope[name] = { type, changes };
      } else if (kind <= 5) {
        const name = this.known(scope, type, true);
        if (!name) continue;
        const value = this.fresh(type, scope);
        if (type === "Int") lines.push(r.chance(0.5) ? `${pad}${name} = (${name} + ${value}) % 1000003` : `${pad}${name} = ${value} % 1000003`);
        else if (type === "Float" && r.chance(0.4)) lines.push(`${pad}${name} ${r.pick(["+=", "-=", "*="])} ${value}`);
        else lines.push(`${pad}${name} = ${value}`);
      } else if (kind === 6 && depth > 0) {
        const index = this.name("i"), limit = r.int(1, 6), seen = { [index]: { type: "Int", changes: false } };
        const also = r.chance(0.5) ? ` && ${this.value("Bool", { ...scope, ...seen }, 1)}` : "";
        lines.push(`${pad}let mut ${index} = 0`, `${pad}while ${index} < ${limit}${also} {`, `${pad}  ${index} = ${index} + 1`, ...inside(seen, true), `${pad}}`);
        Object.assign(scope, seen);
      } else if (kind === 7 && depth > 0) {
        const index = this.name("i"), from = r.int(-2, 3);
        const range = r.one(() => `${from}..${from + r.int(0, 6)}`, () => `${from}..=${from + r.int(0, 5)}`, () => `0..(${this.value("Int", scope, 1)} % 6)`);
        lines.push(`${pad}for ${index} in ${range} {`, ...inside({ [index]: { type: "Int", changes: false } }, true), `${pad}}`);
      } else if ((kind === 8 || kind === 9) && depth > 0) {
        lines.push(`${pad}if ${this.value("Bool", scope, 2)} {`, ...inside({}, inLoop));
        if (r.chance(0.5)) lines.push(`${pad}} else {`, ...inside({}, inLoop));
        lines.push(`${pad}}`);
      } else if (kind === 10 && inLoop) {
        lines.push(`${pad}if ${this.value("Bool", scope, 2)} { ${r.pick(["break", "continue"])} }`);
      } else if (kind === 11 && returns && r.chance(0.5)) {
        lines.push(`${pad}if ${this.value("Bool", scope, 2)} { return ${this.value(returns, scope, 2)} }`);
      } else {
        const name = this.known(scope, type);
        if (name) lines.push(`${pad}print(${name})`);
      }
    }
    if (!lines.length) lines.push(`${pad}print(${this.value("Int", scope, 1)})`);
    this.seen = scope;
    return lines;
  }

  /** The random functions, without a `main`. */
  library() {
    const r = this.random, lines = [];
    for (let count = r.int(1, 4); count > 0; count--) {
      const params = times(r.int(1, 4), () => r.pick(this.types())), returns = r.pick(this.types());
      const name = this.name("f"), names = params.map(() => this.name("p"));
      const scope = Object.fromEntries(names.map((param, index) => [param, { type: params[index], changes: false }]));
      const body = this.block(scope, 2, 1, returns, false);
      let last = this.value(returns, this.seen, 3);
      if (returns === "Float" && r.chance(0.2)) last = this.value("Int", this.seen, 2);
      if (returns === "Int") last += " % 1000003";
      lines.push(`fn ${name}(${names.map((param, index) => `${param}: ${params[index]}`).join(", ")}) -> ${returns} {`, ...body, `  ${last}`, "}");
      this.functions.push({ name, params, returns });
    }
    return `${this.level > 1 ? TYPES : ""}${lines.join("\n")}\n`;
  }
  program() {
    const library = this.library(), lines = [];
    for (const fn of this.functions) for (let call = 0; call < 3; call++)
      lines.push(`  print(${fn.name}(${fn.params.map(param => this.value(param, {}, 1)).join(", ")}))`);
    return `${library}fn main() {\n${[...lines, ...this.block({}, 2, 1, null, false)].join("\n")}\n}\n`;
  }
}
