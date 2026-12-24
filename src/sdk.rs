//! Zero-dependency typed client SDK generator (`aether sdk <file.ae> --lang ts|python`).
//!
//! Emits ready-to-use, strongly-typed external API clients from `.ae` models, enums,
//! and services with zero third-party packages (native `fetch` in TypeScript;
//! stdlib `urllib.request` + `dataclasses` in Python 3.10+).

use crate::ast::*;
use crate::json::escape_str;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SdkLang {
    TypeScript,
    Python,
}

impl std::str::FromStr for SdkLang {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.to_ascii_lowercase().as_str() {
            "ts" | "typescript" => Ok(SdkLang::TypeScript),
            "py" | "python" => Ok(SdkLang::Python),
            other => Err(format!(
                "Unknown SDK language '{}'. Expected 'ts' or 'python'.",
                other
            )),
        }
    }
}

impl SdkLang {
    pub fn filename(self) -> &'static str {
        match self {
            SdkLang::TypeScript => "aether-client.ts",
            SdkLang::Python => "aether_client.py",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            SdkLang::TypeScript => "ts",
            SdkLang::Python => "python",
        }
    }
}

fn ts_type(ty: &TypeExpr) -> String {
    match ty.name.as_str() {
        "String" | "Id" => "string".to_string(),
        "Int" | "Float" => "number".to_string(),
        "Bool" => "boolean".to_string(),
        "Void" => "void".to_string(),
        "Option" => {
            let inner = ty
                .args
                .first()
                .map(ts_type)
                .unwrap_or_else(|| "unknown".to_string());
            format!("Option<{}>", inner)
        }
        "Result" => {
            let ok_t = ty
                .args
                .first()
                .map(ts_type)
                .unwrap_or_else(|| "unknown".to_string());
            let err_t = ty
                .args
                .get(1)
                .map(ts_type)
                .unwrap_or_else(|| "string".to_string());
            format!("Result<{}, {}>", ok_t, err_t)
        }
        "List" => {
            let inner = ty
                .args
                .first()
                .map(ts_type)
                .unwrap_or_else(|| "unknown".to_string());
            format!("{}[]", inner)
        }
        "Map" => {
            let k = match ty.args.as_slice() {
                [key, _] => ts_type(key),
                _ => "string".to_string(),
            };
            let v = ty
                .args
                .last()
                .map(ts_type)
                .unwrap_or_else(|| "unknown".to_string());
            format!("Record<{}, {}>", k, v)
        }
        other if !ty.args.is_empty() => format!(
            "{other}<{}>",
            ty.args.iter().map(ts_type).collect::<Vec<_>>().join(", ")
        ),
        other => other.to_string(),
    }
}

fn py_type(ty: &TypeExpr) -> String {
    match ty.name.as_str() {
        "String" | "Id" => "str".to_string(),
        "Int" => "int".to_string(),
        "Float" => "float".to_string(),
        "Bool" => "bool".to_string(),
        "Void" => "None".to_string(),
        "Option" => {
            let inner = ty
                .args
                .first()
                .map(py_type)
                .unwrap_or_else(|| "Any".to_string());
            format!("Optional[{}]", inner)
        }
        "Result" => "dict[str, Any]".to_string(),
        "List" => {
            let inner = ty
                .args
                .first()
                .map(py_type)
                .unwrap_or_else(|| "Any".to_string());
            format!("list[{}]", inner)
        }
        "Map" => {
            let k = match ty.args.as_slice() {
                [key, _] => py_type(key),
                _ => "str".to_string(),
            };
            let v = ty
                .args
                .last()
                .map(py_type)
                .unwrap_or_else(|| "Any".to_string());
            format!("dict[{}, {}]", k, v)
        }
        other if !ty.args.is_empty() => format!(
            "{other}[{}]",
            ty.args.iter().map(py_type).collect::<Vec<_>>().join(", ")
        ),
        other => other.to_string(),
    }
}

pub fn emit_sdk(program: &Program, lang: SdkLang) -> String {
    let brand = crate::brand::Brand::for_program(program);
    let mut out = match lang {
        SdkLang::TypeScript => emit_ts_sdk(program),
        SdkLang::Python => emit_python_sdk(program),
    };
    // Keep existing imports and avoid masking a user-defined type.
    let alias = match brand {
        crate::brand::Brand::Smoke => Some("SmokeClient"),
        crate::brand::Brand::Onza => Some("OnzaClient"),
        crate::brand::Brand::Orkalio => Some("OrkalioClient"),
        _ => None,
    };
    if let Some(alias_name) = alias {
        if !program.items.iter().any(|item| match item {
            Item::Model(m) => m.name == alias_name,
            Item::Enum(e) => e.name == alias_name,
            _ => false,
        }) {
            out.push_str(&match lang {
                SdkLang::TypeScript => format!("\nexport {{ AetherClient as {alias_name} }};\n"),
                SdkLang::Python => format!("\n{alias_name} = AetherClient\n"),
            });
        }
    }
    out
}

fn emit_ts_sdk(program: &Program) -> String {
    let mut out = String::new();
    let compiler = crate::brand::Brand::for_program(program).compiler_label();
    out.push_str(&format!("// Generated by {compiler} for TypeScript\n"));
    out.push_str("export type Option<T> = { _tag: \"Some\"; value: T } | { _tag: \"None\" };\n");
    out.push_str("export type Result<T, E = string> = { _tag: \"Ok\"; value: T } | { _tag: \"Err\"; error: E };\n\n");

    for item in &program.items {
        if let Item::Enum(e) = item {
            let variants: Vec<String> = e
                .variants
                .iter()
                .map(|v| match &v.payload {
                    Some(p) => {
                        format!("{{ _tag: {}; value: {} }}", escape_str(&v.name), ts_type(p))
                    }
                    None => escape_str(&v.name),
                })
                .collect();
            out.push_str(&format!(
                "export type {} = {};\n",
                e.name,
                variants.join(" | ")
            ));
        }
    }
    out.push('\n');

    for item in &program.items {
        if let Item::Model(m) = item {
            let suffix = if m.type_params.is_empty() {
                String::new()
            } else {
                format!(
                    "<{}>",
                    m.type_params
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            out.push_str(&format!("export interface {}{suffix} {{\n", m.name));
            for f in &m.fields {
                out.push_str(&format!("  {}: {};\n", f.name, ts_type(&f.ty)));
            }
            out.push_str("}\n\n");
        }
    }

    out.push_str(
        r#"export interface AetherClientOptions {
  baseUrl: string;
  token?: string;
  fetch?: typeof fetch;
}

export class AetherClient {
  private readonly baseUrl: string;
  private token: string | null;
  private readonly fetchImpl: typeof fetch;

  constructor(opts: string | AetherClientOptions) {
    if (typeof opts === "string") {
      this.baseUrl = opts.replace(/\/+$/, "");
      this.token = null;
      this.fetchImpl = fetch;
    } else {
      this.baseUrl = opts.baseUrl.replace(/\/+$/, "");
      this.token = opts.token ?? null;
      this.fetchImpl = opts.fetch ?? fetch;
    }
  }

  setToken(token: string | null): void {
    this.token = token;
  }

  async rpc<T = unknown>(service: string, method: string, args: unknown[]): Promise<T> {
    const headers: Record<string, string> = { "Content-Type": "application/json" };
    if (this.token) headers["Authorization"] = `Bearer ${this.token}`;
    const res = await this.fetchImpl(`${this.baseUrl}/_aether/rpc/${service}/${method}`, {
      method: "POST",
      headers,
      body: JSON.stringify({ args }),
    });
    const data = (await res.json()) as { result?: T; error?: string };
    if (!res.ok) throw new Error(data.error || `RPC ${service}.${method} failed (${res.status})`);
    return data.result as T;
  }

  async health(): Promise<Record<string, unknown>> {
    const res = await this.fetchImpl(`${this.baseUrl}/_aether/health`);
    return (await res.json()) as Record<string, unknown>;
  }

  async metrics(): Promise<Record<string, unknown>> {
    const res = await this.fetchImpl(`${this.baseUrl}/_aether/metrics?format=json`);
    return (await res.json()) as Record<string, unknown>;
  }

  async upload(data: Blob | Uint8Array | ArrayBuffer, filename = "upload.bin", contentType = "application/octet-stream"): Promise<{ ok: boolean; id: string; url: string; size: number }> {
    const headers: Record<string, string> = { "Content-Type": contentType, "X-Filename": filename };
    if (this.token) headers["Authorization"] = `Bearer ${this.token}`;
    const res = await this.fetchImpl(`${this.baseUrl}/_aether/upload`, { method: "POST", headers, body: data as BodyInit });
    return (await res.json()) as { ok: boolean; id: string; url: string; size: number };
  }
"#,
    );

    for item in &program.items {
        if let Item::Service(s) = item {
            out.push_str(&format!("\n  readonly {} = {{\n", s.name));
            for m in &s.methods {
                let params: Vec<String> = m
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, ts_type(&p.ty)))
                    .collect();
                let pnames: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
                let ret = m
                    .return_type
                    .as_ref()
                    .map(ts_type)
                    .unwrap_or_else(|| "unknown".to_string());
                out.push_str(&format!(
                    "    {}: ({}): Promise<{}> => this.rpc<{}>({}, {}, [{}]),\n",
                    m.name,
                    params.join(", "),
                    ret,
                    ret,
                    escape_str(&s.name),
                    escape_str(&m.name),
                    pnames.join(", ")
                ));
            }
            out.push_str("  };\n");
        }
    }

    out.push_str("}\n");
    out
}

fn emit_python_sdk(program: &Program) -> String {
    let mut out = String::new();
    let compiler = crate::brand::Brand::for_program(program).compiler_label();
    out.push_str(&format!("# Generated by {compiler} for Python 3.10+\n"));
    out.push_str("from __future__ import annotations\n");
    out.push_str("from dataclasses import dataclass\n");
    out.push_str("from typing import Any, Optional, Generic, TypeVar\n");
    out.push_str("import json\n");
    out.push_str("import urllib.request\n\n");

    for item in &program.items {
        if let Item::Model(m) = item {
            let suffix = if m.type_params.is_empty() {
                String::new()
            } else {
                for param in &m.type_params {
                    out.push_str(&format!("{} = TypeVar('{}')\n", param.name, param.name));
                }
                format!(
                    "(Generic[{}])",
                    m.type_params
                        .iter()
                        .map(|p| p.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            out.push_str("@dataclass\n");
            out.push_str(&format!("class {}{suffix}:\n", m.name));
            if m.fields.is_empty() {
                out.push_str("    pass\n");
            } else {
                for f in &m.fields {
                    out.push_str(&format!("    {}: {}\n", f.name, py_type(&f.ty)));
                }
            }
            out.push('\n');
        }
    }

    for item in &program.items {
        if let Item::Service(s) = item {
            out.push_str(&format!("class _{}Proxy:\n", s.name));
            out.push_str("    def __init__(self, client: AetherClient) -> None:\n");
            out.push_str("        self._client = client\n\n");
            for m in &s.methods {
                let mut params = vec!["self".to_string()];
                for p in &m.params {
                    params.push(format!("{}: {}", p.name, py_type(&p.ty)));
                }
                let pnames: Vec<String> = m.params.iter().map(|p| p.name.clone()).collect();
                out.push_str(&format!(
                    "    def {}({}) -> Any:\n        return self._client.rpc({}, {}, [{}])\n\n",
                    m.name,
                    params.join(", "),
                    escape_str(&s.name),
                    escape_str(&m.name),
                    pnames.join(", ")
                ));
            }
        }
    }

    out.push_str(
        r#"class AetherClient:
    def __init__(self, base_url: str, token: Optional[str] = None) -> None:
        self.base_url = base_url.rstrip("/")
        self.token = token
"#,
    );
    for item in &program.items {
        if let Item::Service(s) = item {
            out.push_str(&format!(
                "        self.{} = _{}Proxy(self)\n",
                s.name, s.name
            ));
        }
    }
    out.push_str(
        r#"
    def rpc(self, service: str, method: str, args: list[Any]) -> Any:
        headers = {"Content-Type": "application/json"}
        if self.token:
            headers["Authorization"] = f"Bearer {self.token}"
        payload = json.dumps({"args": args}).encode("utf-8")
        req = urllib.request.Request(
            f"{self.base_url}/_aether/rpc/{service}/{method}",
            data=payload,
            headers=headers,
            method="POST",
        )
        with urllib.request.urlopen(req) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            return data.get("result")

    def health(self) -> dict[str, Any]:
        with urllib.request.urlopen(f"{self.base_url}/_aether/health") as resp:
            return json.loads(resp.read().decode("utf-8"))

    def metrics(self) -> dict[str, Any]:
        with urllib.request.urlopen(f"{self.base_url}/_aether/metrics?format=json") as resp:
            return json.loads(resp.read().decode("utf-8"))
"#,
    );

    out
}
