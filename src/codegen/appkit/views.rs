use super::*;
fn inferred(name: &str) -> Code {
    if let Some(element) = name.strip_prefix("List<").and_then(|t| t.strip_suffix('>')) {
        return Ok(format!("[{}]", inferred(element)?));
    }
    if name.contains('<') || name == "Unknown" {
        return Err(format!("Unsupported AppKit binding type '{name}'."));
    }
    ty(&TypeExpr {
        name: name.into(),
        args: vec![],
        span: Default::default(),
    })
}
fn has_slot(nodes: &[UiNode]) -> bool {
    nodes.iter().any(|n| match n {
        UiNode::Element { tag, children, .. } => tag == "Slot" || has_slot(children),
        UiNode::If {
            then_nodes,
            else_nodes,
            ..
        } => has_slot(then_nodes) || has_slot(else_nodes),
        UiNode::For { body, .. } => has_slot(body),
        _ => false,
    })
}
impl Emitter<'_> {
    pub(super) fn view(&mut self, v: &ViewDecl) -> Code {
        if !v.on_live.is_empty() || !v.on_channel.is_empty() {
            return Err("AppKit views cannot subscribe to web services.".into());
        }
        self.actions = v
            .methods
            .iter()
            .map(|m| m.name.clone())
            .chain(
                v.params
                    .iter()
                    .filter(|p| p.ty.name == "Action")
                    .map(|p| p.name.clone()),
            )
            .collect();
        let mut text = format!("@MainActor struct oz_{}: View {{\n", v.name);
        let mut params = vec![];
        let mut init = String::new();
        let slot = has_slot(&v.render);
        for p in &v.params {
            let t = ty(&p.ty)?;
            text.push_str(&format!("let oz_{}: {t}\n", p.name));
            let esc = if p.ty.name == "Action" {
                "@escaping "
            } else {
                ""
            };
            params.push(format!("oz_{}: {esc}{t}", p.name));
            init.push_str(&format!("self.oz_{} = oz_{}\n", p.name, p.name));
        }
        if slot {
            text.push_str("let ozSlot: () -> AnyView\n");
            params.push("@ViewBuilder content: @escaping () -> Content".into());
            init.push_str("self.ozSlot = { AnyView(content()) }\n");
        }
        let binding = |span| {
            inferred(
                self.program
                    .inferred_lets
                    .get(&span)
                    .ok_or("AppKit needs an inferred binding type.")?,
            )
        };
        for s in &v.states {
            let t = if let Some(t) = &s.ty {
                ty(t)?
            } else {
                binding(s.name_span)?
            };
            text.push_str(&format!("@State var oz_{}: {t}\n", s.name));
            init.push_str(&format!(
                "_oz_{} = State(initialValue: {})\n",
                s.name,
                self.expr(&s.init)?
            ));
        }
        text.push_str(&format!(
            "init{}({}) {{\n{init}}}\n",
            if slot { "<Content: View>" } else { "" },
            params.join(", ")
        ));
        for d in &v.deriveds {
            text.push_str(&format!(
                "var oz_{}: {} {{ {} }}\n",
                d.name,
                binding(d.name_span)?,
                self.expr(&d.expr)?
            ));
        }
        for f in &v.methods {
            text.push_str(&self.function(f, true)?);
        }
        text.push_str(&format!(
            "var body: some View {{\nVStack(alignment: .leading, spacing: 0) {{\n{}}}\n",
            self.nodes(&v.render)?
        ));
        if let Some(mount) = &v.on_mount {
            text.push_str(&format!(".task {{\n{}\n}}\n", self.block(mount, false)?));
        }
        self.actions.clear();
        Ok(text + "}\n}\n")
    }
    fn nodes(&self, nodes: &[UiNode]) -> Code {
        let mut text = String::new();
        for n in nodes {
            match n {
                UiNode::If {
                    cond,
                    then_nodes,
                    else_nodes,
                    ..
                } => {
                    text.push_str(&format!(
                        "if {} {{\n{}}}",
                        self.expr(cond)?,
                        self.nodes(then_nodes)?
                    ));
                    if !else_nodes.is_empty() {
                        text.push_str(&format!(" else {{\n{}}}", self.nodes(else_nodes)?));
                    }
                }
                UiNode::For {
                    var, iter, body, ..
                } => {
                    let value = self.expr(iter)?;
                    let key = match body.first() {
                        Some(UiNode::Element { props, .. }) => {
                            props.iter().find(|p| p.name.as_deref() == Some("key"))
                        }
                        _ => None,
                    };
                    if let Some(p) = key {
                        text.push_str(&format!(
                            "OzEach({value}, key: {{ oz_{var} in {} }}) {{ oz_{var} in\n{}}}",
                            self.expr(&p.value)?,
                            self.nodes(body)?
                        ));
                    } else {
                        text.push_str(&format!(
                            "OzEach({value}) {{ oz_{var} in\n{}}}",
                            self.nodes(body)?
                        ));
                    }
                }
                UiNode::Element {
                    tag,
                    props,
                    children,
                    ..
                } => text.push_str(&self.element(tag, props, children)?),
                _ => return Err("Use if/else for native view conditions.".into()),
            }
            text.push('\n');
        }
        Ok(text)
    }
    fn element(&self, tag: &str, props: &[UiProp], children: &[UiNode]) -> Code {
        let prop = |key: &str| {
            props
                .iter()
                .find(|p| p.name.as_deref().unwrap_or("") == key)
        };
        let get = |key: &str, fallback: &str| {
            prop(key)
                .map(|p| self.expr(&p.value))
                .unwrap_or_else(|| Ok(fallback.to_string()))
        };
        // A controlled value belongs to the parent. Only a bind expression
        // supplies writable state. Both forms can observe user changes.
        let binding = |key: &str, fallback: &str| -> Code {
            let value = get(key, fallback)?;
            if prop(key).is_some_and(|p| matches!(p.value.kind, ExprKind::Bind(_))) {
                Ok(value)
            } else {
                Ok(format!(".constant({value})"))
            }
        };
        let style = get("class", "\"\"")?;
        let id = get("control_id", "\"\"")?;
        let label = get("label", "\"\"")?;
        let hint = get("placeholder", "\"\"")?;
        let body = self.nodes(children)?;
        let mut code = match tag {
            "Slot" => "ozSlot()".into(),
            "Page" | "Row" | "Column" => format!(
                "OzStack({}, {style}, {}, {}) {{\n{body}}}",
                literal(tag),
                get("gap", "8")?,
                get("align", "\"leading\"")?
            ),
            "Heading" | "Subheading" | "Text" => {
                format!("OzLabel({}, {}, {style})", get("", "\"\"")?, literal(tag))
            }
            "Button" => format!(
                "OzButton({}, {style}, {}, {id}, {}, {})",
                get("", "\"\"")?,
                get("active", "false")?,
                get("accessibility_label", "\"\"")?,
                get("on_click", "{}")?
            ),
            "Input" | "Textarea" => {
                if prop("on_change").is_some() {
                    return Err(
                        "AppKit Input does not support on_change yet. Read the bound value.".into(),
                    );
                }
                let value = binding("value", "\"\"")?;
                let multi = tag == "Textarea";
                let submit = get("on_submit", "{}")?;
                // Preserve existing host overrides for ordinary fields.
                let kind = if let Some(kind) = prop("kind") {
                    format!(", {}", self.expr(&kind.value)?)
                } else {
                    String::new()
                };
                format!("OzInput({value}, {multi}, {id}, {label}, {hint}, {style}, {submit}{kind})")
            }
            "Image" => format!(
                "OzPicture({}, {}, {style})",
                get("src", "\"\"")?,
                get("alt", "\"\"")?
            ),
            "CodeBlock" => format!("OzCode({}, {style})", get("code", "\"\"")?),
            "Checkbox" => format!(
                "OzCheckbox({}, {label}, {style}, {id}, {})",
                binding("checked", "false")?,
                get("on_change", "nil")?
            ),
            "Select" => {
                let value = binding("value", "\"\"")?;
                if prop("labels").is_some() {
                    return Err(
                        "AppKit Select does not support labels yet. Show the option values.".into(),
                    );
                }
                let options = get("options", "[]")?;
                if ["class", "control_id", "on_change", "on_cancel"]
                    .iter()
                    .any(|k| prop(k).is_some())
                {
                    format!(
                        "OzSelect({value}, {options}, {label}, {style}, {id}, {}, {})",
                        get("on_change", "nil")?,
                        get("on_cancel", "nil")?
                    )
                } else {
                    format!("OzSelect({value}, {options}, {label})")
                }
            }
            _ => {
                let view = self
                    .program
                    .items
                    .iter()
                    .find_map(|item| match item {
                        Item::View(v) if v.name == tag => Some(v),
                        _ => None,
                    })
                    .ok_or_else(|| format!("AppKit does not support widget '{tag}'."))?;
                let mut params = vec![];
                for p in &view.params {
                    let val = if let Some(a) = prop(&p.name) {
                        self.expr(&a.value)?
                    } else if let Some(default) = &p.default {
                        self.expr(default)?
                    } else {
                        return Err(format!("Pass '{tag}.{}' by name on AppKit.", p.name));
                    };
                    params.push(format!("oz_{}: {val}", p.name));
                }
                let mut call = format!("oz_{tag}({})", params.join(", "));
                if has_slot(&view.render) {
                    call.push_str(&format!(" {{\n{body}}}"));
                }
                call
            }
        };
        if let Some(p) = prop("disabled") {
            code.push_str(&format!(".disabled({})", self.expr(&p.value)?));
        }
        if let Some(p) = prop("key") {
            code.push_str(&format!(".id({})", self.expr(&p.value)?));
        }
        Ok(code)
    }
}
