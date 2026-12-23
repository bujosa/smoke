//! Embedded starters. Preview and creation use the same file plan.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::package::is_valid_package_name;
use crate::{brand::Brand, json::Json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectTemplate {
    Fullstack,
    Zarpa,
    Simple,
    Api,
    Endpoint,
    Web,
    Mobile,
    Edge,
    Worker,
    Minimal,
    Animation,
    Console,
    Routines,
    Package,
}

type Asset = (&'static str, &'static str);

pub struct Starter {
    pub template: ProjectTemplate,
    pub name: &'static str,
    pub summary: [&'static str; 2],
    pub edit: &'static str,
    pub target: Option<&'static str>,
    pub preview: Option<&'static str>,
    assets: &'static [Asset],
    guide: &'static str,
}

macro_rules! files {
    ($dir:literal, $($name:literal),+ $(,)?) => {
        &[$(($name, include_str!(concat!("../templates/", $dir, "/", $name)))),+]
    };
}

use ProjectTemplate::*;

pub const STARTERS: &[Starter] = &[
    Starter {
        template: Fullstack,
        name: "fullstack",
        summary: ["Notes app with an API and SQLite", "App de notas con API y SQLite"],
        edit: "src/views.ae",
        target: Some("all"),
        preview: Some("/"),
        assets: files!("fullstack", "aether.json", "app.ae", "src/models.ae", "src/services.ae", "src/views.ae"),
        guide: include_str!("../templates/fullstack/guide.md"),
    },
    Starter {
        template: Zarpa,
        name: "zarpa",
        summary: ["Internal tool with accounts, lists and forms", "Herramienta interna con cuentas, listas y formularios"],
        edit: "app.ae",
        target: Some("all"),
        preview: Some("/"),
        assets: &[("aether.json", include_str!("../templates/minimal/aether.json")), ("app.ae", include_str!("../templates/zarpa/app.ae"))],
        guide: include_str!("../templates/zarpa/guide.md"),
    },
    Starter {
        template: Simple,
        name: "simple",
        summary: ["One file for a shared task list, API and SQLite", "Tareas compartidas, API y SQLite en un archivo"],
        edit: "app.ae",
        target: Some("all"),
        preview: Some("/"),
        assets: &[("aether.json", include_str!("../templates/minimal/aether.json")), ("app.ae", include_str!("../templates/simple/app.ae"))],
        guide: "Add a task, check it and reload. Open /_orkalio/docs to try the API. This shared list has public read and write access. Use a service for private data.",
    },
    Starter {
        template: Endpoint,
        name: "endpoint",
        summary: ["Hello, world! at GET /hello with a test", "Hello, world! en GET /hello con una prueba"],
        edit: "app.ae",
        target: Some("server"),
        preview: Some("/hello"),
        assets: &[("aether.json", include_str!("../templates/api/aether.json")), ("app.ae", include_str!("../templates/endpoint/app.ae"))],
        guide: include_str!("../templates/endpoint/guide.md"),
    },
    Starter {
        template: Api,
        name: "api",
        summary: ["REST API with SQLite and OpenAPI", "API REST con SQLite y OpenAPI"],
        edit: "src/services.ae",
        target: Some("server"),
        preview: Some("/_orkalio/docs"),
        assets: files!("api", "aether.json", "app.ae", "src/models.ae", "src/services.ae"),
        guide: include_str!("../templates/api/guide.md"),
    },
    Starter {
        template: Web,
        name: "web",
        summary: ["Static site with a local checklist", "Web estática con lista de tareas local"],
        edit: "app.ae",
        target: Some("web"),
        preview: Some("/"),
        assets: files!("web", "aether.json", "app.ae", "styles.css"),
        guide: "Check a task and reload the page. The browser saves your progress locally. Change the primary color in `theme Tinta` in `app.ae` or the headline font in `styles.css`. To publish the site, serve the contents of dist/web as static files.",
    },
    Starter {
        template: Mobile,
        name: "mobile",
        summary: ["Offline Expo app with haptics", "App Expo sin conexión con respuesta háptica"],
        edit: "app.ae",
        target: Some("mobile"),
        preview: Some("/"),
        assets: files!("mobile", "aether.json", "app.ae"),
        guide: include_str!("../templates/mobile/guide.md"),
    },
    Starter {
        template: Edge,
        name: "edge",
        summary: ["Stateless HTTP worker using fetch", "Worker HTTP sin estado con fetch"],
        edit: "app.ae",
        target: Some("edge"),
        preview: Some("/api/hello/Ada"),
        assets: files!("edge", "aether.json", "app.ae"),
        guide: include_str!("../templates/edge/guide.md"),
    },
    Starter {
        template: Worker,
        name: "worker",
        summary: ["Background jobs with a local SQLite queue", "Tareas en segundo plano con cola local de SQLite"],
        edit: "app.ae",
        target: Some("server"),
        preview: Some("/_orkalio/docs"),
        assets: files!("worker", "aether.json", "app.ae"),
        guide: include_str!("../templates/worker/guide.md"),
    },
    Starter {
        template: Minimal,
        name: "minimal",
        summary: ["One file to learn Aether", "Un archivo para aprender Aether"],
        edit: "app.ae",
        target: Some("all"),
        preview: Some("/"),
        assets: files!("minimal", "aether.json", "app.ae"),
        guide: "Type a name in the input. Change the greeting function and its test in app.ae. The default build generates web, server and mobile outputs.",
    },
    Starter {
        template: Animation,
        name: "animation",
        summary: ["Animated canvas with a portable HTML file", "Animación en un archivo HTML portátil"],
        edit: "app.ae",
        target: Some("html"),
        preview: Some("dist/html/index.html"),
        assets: files!("animation","aether.json","app.ae"),
        guide: "Run `aether verify` and open `dist/html/index.html`. Change the arc in `app.ae`. To record, install Node, FFmpeg and `npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100`. Run `aether video --out moon.mp4`. Add `--audio track.mp3` for a local soundtrack.",
    },
    Starter {
        template: Console,
        name: "console",
        summary: ["Hello, world! in the terminal", "Hello, world! en la terminal"],
        edit: "app.ae",
        target: Some("console"),
        preview: None,
        assets: files!("console","aether.json","app.ae"),
        guide: "Run the example with aether run. Change the greeting in app.ae and run aether verify to test and build it.",
    },
    Starter {
        template: Routines,
        name: "routines",
        summary: ["Concurrent tasks with a shared deadline", "Tareas concurrentes con un plazo compartido"],
        edit: "app.ae",
        target: Some("console"),
        preview: None,
        assets: &[("aether.json", include_str!("../templates/console/aether.json")), ("app.ae", include_str!("../templates/routines/app.ae"))],
        guide: "Run `aether test` and `aether run`. The result is 20. In `app.ae`, `parallel.map` runs up to two tasks at once, waits up to one second for the batch and preserves input order. The second test sends one message from a `spawn` block through a typed channel. Replace `time.wait` with your own operation.",
    },
    Starter {
        template: Package,
        name: "package",
        summary: ["Reusable library with tests", "Biblioteca reutilizable con pruebas"],
        edit: "src/lib.ae",
        target: None,
        preview: None,
        assets: files!("package", "aether.json", "src/lib.ae", "README.md"),
        guide: "",
    },
];

impl ProjectTemplate {
    pub fn parse(name: &str) -> Result<Self, String> {
        Self::parse_localized(name, false)
    }

    pub fn parse_localized(name: &str, spanish: bool) -> Result<Self, String> {
        STARTERS
            .iter()
            .find(|s| s.name == name)
            .map(|s| s.template)
            .ok_or_else(|| {
                let names = STARTERS
                    .iter()
                    .map(|s| s.name.to_string())
                    .collect::<Vec<_>>();
                let hint = crate::checker::closest_match(name, &names)
                    .map(|n| {
                        if spanish {
                            format!(" ¿Quisiste decir '{n}'?")
                        } else {
                            format!(" Did you mean '{n}'?")
                        }
                    })
                    .unwrap_or_default();
                if spanish {
                    format!("No existe la plantilla '{name}'.{hint} Usa 'aether new --list --es'.")
                } else {
                    format!("Unknown template '{name}'.{hint} Try 'aether new --list'.")
                }
            })
    }

    pub fn starter(self) -> &'static Starter {
        STARTERS
            .iter()
            .find(|s| s.template == self)
            .expect("missing starter")
    }
}

impl Starter {
    pub fn entry(&self) -> &'static str {
        if self.template == Package {
            "src/lib.ae"
        } else {
            "app.ae"
        }
    }

    fn guide_es(&self) -> &'static str {
        match self.template {
            Fullstack => include_str!("../templates/fullstack/guide.es.md"),
            Zarpa => include_str!("../templates/zarpa/guide.es.md"),
            Simple => "Añade una tarea, márcala y recarga la página. Prueba la API en /_orkalio/docs. La lista permite lectura y escritura públicas. Usa un servicio con permisos para datos privados.",
            Endpoint => include_str!("../templates/endpoint/guide.es.md"),
            Api => include_str!("../templates/api/guide.es.md"),
            Web => "Marca una tarea y recarga la página. El navegador conserva los cambios. Edita `theme Tinta` en `app.ae` para cambiar el color principal o `styles.css` para personalizar el título. La web compilada queda en `dist/web/`.",
            Mobile => "Edita `theme Calma` en `app.ae` para cambiar los colores, los espacios y la animación del título. Usa Expo Go compatible con SDK 52. Para probar la app, entra en `dist/mobile`, ejecuta `npm install`, comprueba los tipos con `npm run typecheck` y luego `npm start`. El contador funciona sin conexión. La vibración depende del dispositivo.",
            Edge => "Prueba `GET /api/hello/Ada`. La compilación genera `dist/edge/worker.mjs` con un controlador Fetch sin estado.",
            Worker => include_str!("../templates/worker/guide.es.md"),
            Minimal => "Cambia el saludo en `app.ae` y actualiza la prueba del mismo archivo.",
            Animation => "Ejecuta `aether verify` y abre `dist/html/index.html`. Cambia la trayectoria en `app.ae`. Para grabar, instala Node y FFmpeg. Ejecuta `npm install --prefix target/render --no-save @napi-rs/canvas@0.1.100` y luego `aether video --out luna.mp4`. Añade `--audio pista.mp3` para incluir una pista local.",
            Routines => "Ejecuta `aether test` y `aether run`. Verás 20. En `app.ae`, `parallel.map` ejecuta hasta dos tareas a la vez, da un segundo al lote y conserva el orden de entrada. La segunda prueba envía un mensaje desde `spawn` por un canal tipado. Sustituye `time.wait` por tu operación.",
            Console => "Ejecuta el ejemplo con aether run. Edita el saludo en app.ae y usa aether verify para probarlo y compilarlo.",
            Package => "",
        }
    }

    pub fn next_steps(&self) -> &'static [&'static str] {
        match self.template {
            Animation => &["aether verify"],
            Endpoint => &["aether test", "aether dev"],
            Routines => &["aether test", "aether run"],
            Console => &["aether run"],
            Package => &["aether check", "aether test", "aether pkg pack"],
            Mobile => &[
                "aether build",
                "cd dist/mobile",
                "npm install",
                "npm run typecheck",
                "npm start",
            ],
            _ => &["aether dev"],
        }
    }
}

pub struct ProjectPlan {
    dir: PathBuf,
    spanish: bool,
    files: Vec<(String, String)>,
    brand: Brand,
    starter: &'static Starter,
}

impl ProjectPlan {
    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(|(path, _)| path.as_str())
    }

    pub fn report(&self, preview: bool) -> Json {
        let starter = self.starter;
        Json::obj(vec![
            ("ok", Json::Bool(true)),
            ("dry_run", Json::Bool(preview)),
            ("directory", Json::s(self.dir.display().to_string())),
            ("template", Json::s(starter.name)),
            ("language", Json::s(if self.spanish { "es" } else { "en" })),
            ("entry", Json::s(self.brand.text(starter.entry()))),
            ("edit", Json::s(self.brand.text(starter.edit))),
            ("target", starter.target.map(Json::s).unwrap_or(Json::Null)),
            (
                "preview",
                starter
                    .preview
                    .map(|p| {
                        Json::s(if self.brand == Brand::Onza {
                            p.replace("/_orkalio/", "/_onza/")
                        } else {
                            p.to_owned()
                        })
                    })
                    .unwrap_or(Json::Null),
            ),
            ("files", Json::Arr(self.paths().map(Json::s).collect())),
            (
                "next",
                Json::Arr(
                    starter
                        .next_steps()
                        .iter()
                        .map(|s| Json::s(self.brand.text(s)))
                        .collect(),
                ),
            ),
        ])
    }

    pub fn write(&self) -> Result<Vec<PathBuf>, String> {
        check_destination(&self.dir, self.spanish)?;
        fs::create_dir_all(&self.dir)
            .map_err(|e| format!("Failed creating '{}': {e}", self.dir.display()))?;
        let mut written = Vec::new();
        for (name, source) in &self.files {
            let path = self.dir.join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Failed creating '{}': {e}", parent.display()))?;
            }
            fs::File::create_new(&path)
                .and_then(|mut f| f.write_all(source.as_bytes()))
                .map_err(|e| format!("Failed writing '{}': {e}", path.display()))?;
            written.push(path);
        }
        Ok(written)
    }
}

fn check_destination(dir: &Path, spanish: bool) -> Result<(), String> {
    if dir.is_symlink() {
        if spanish {
            return Err(format!(
                "Elige una carpeta en lugar del enlace simbólico '{}'.",
                dir.display()
            ));
        }
        return Err(format!(
            "Choose a directory instead of the symbolic link '{}'.",
            dir.display()
        ));
    }
    if dir.exists() {
        let mut entries =
            fs::read_dir(dir).map_err(|e| format!("Cannot inspect '{}': {e}", dir.display()))?;
        if entries.next().is_some() {
            if spanish {
                return Err(format!(
                    "La carpeta '{}' ya contiene archivos. Elige otra carpeta.",
                    dir.display()
                ));
            }
            return Err(format!(
                "Target directory '{}' is not empty. Choose a new directory name.",
                dir.display()
            ));
        }
    }
    Ok(())
}

pub fn plan_project(
    dir: &Path,
    name: &str,
    template: ProjectTemplate,
    spanish: bool,
) -> Result<ProjectPlan, String> {
    plan_project_for(dir, name, template, spanish, Brand::Aether)
}

pub fn plan_project_for(
    dir: &Path,
    name: &str,
    template: ProjectTemplate,
    spanish: bool,
    brand: Brand,
) -> Result<ProjectPlan, String> {
    if name.trim().is_empty()
        || name.contains(['"', '\\', '{', '}', '/'])
        || name.chars().any(char::is_control)
    {
        if spanish {
            return Err("Usa un nombre sencillo. Prueba 'aether new mi-app --es'.".into());
        }
        return Err("Use a simple project name, for example 'aether new my-app'.".into());
    }
    if template == Package && !is_valid_package_name(name) {
        if spanish {
            return Err("Empieza con una letra minúscula o un dígito. Usa hasta 64 letras minúsculas, dígitos, '-' o '_'.".into());
        }
        return Err("Package names must start with a lowercase letter or digit and use up to 64 lowercase letters, digits, '-' or '_'.".into());
    }
    check_destination(dir, spanish)?;
    Ok(render_project(dir, name, template, spanish, brand))
}

pub fn example(template: ProjectTemplate, brand: Brand) -> Json {
    localized_example(template, brand, false)
}

pub fn localized_example(template: ProjectTemplate, brand: Brand, spanish: bool) -> Json {
    let plan = render_project(Path::new("."), "demo", template, spanish, brand);
    let files = plan
        .files
        .into_iter()
        .filter(|(path, _)| Brand::from_source(Path::new(path)).is_some())
        .map(|(path, source)| Json::obj(vec![("path", Json::s(path)), ("source", Json::s(source))]))
        .collect();
    Json::obj(vec![
        ("template", Json::s(template.starter().name)),
        ("files", Json::Arr(files)),
    ])
}

// Only bundled template text uses {{English|Spanish}}. Resolve the language
// before injecting project names, keeping ordinary placeholders like {{TITLE}}.
fn starter_labels(text: &str, spanish: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for part in text.split_inclusive("}}") {
        if let Some((prefix, options)) = part.strip_suffix("}}").and_then(|s| s.rsplit_once("{{")) {
            if let Some((en, es)) = options.split_once('|') {
                out.push_str(prefix);
                out.push_str(if spanish { es } else { en });
                continue;
            }
        }
        out.push_str(part);
    }
    out
}

fn render_project(
    dir: &Path,
    name: &str,
    template: ProjectTemplate,
    spanish: bool,
    brand: Brand,
) -> ProjectPlan {
    let starter = template.starter();
    let title = name.replace(['-', '_'], " ");
    let mut assets = starter.assets.to_vec();
    if template == Zarpa && spanish {
        assets.retain(|(path, _)| *path != "app.ae");
        assets.push(("app.ae", include_str!("../templates/zarpa/app.es.ae")));
    }
    if matches!(template, Fullstack | Zarpa | Simple | Api | Worker) {
        assets.push((
            ".env.example",
            include_str!("../templates/shared/env.example"),
        ));
    }
    if matches!(template, Console | Routines | Animation) {
        assets.push(("README.md", "# {{NAME}}\n\n{{GUIDE}}\n"));
    } else if spanish {
        assets.retain(|(path, _)| *path != "README.md");
        assets.push((
            "README.md",
            if template == Package {
                include_str!("../templates/package/README.es.md")
            } else {
                include_str!("../templates/shared/README.es.md")
            },
        ));
    } else if template != Package {
        assets.push(("README.md", include_str!("../templates/shared/README.md")));
    }
    assets.push((".gitignore", include_str!("../templates/shared/gitignore")));
    assets.push(("AGENTS.md", include_str!("../templates/shared/AGENTS.md")));

    let files = assets
        .into_iter()
        .map(|(path, text)| {
            let source = starter_labels(text, spanish)
                .replace("{{EDIT}}", starter.edit)
                .replace("{{PREVIEW}}", starter.preview.unwrap_or_default())
                .replace(
                    "{{GUIDE}}",
                    if spanish {
                        starter.guide_es()
                    } else {
                        starter.guide
                    }
                    .trim(),
                );
            let mut source = brand.text(&source);
            if brand == Brand::Onza {
                source = source.replace("/_orkalio/docs", "/_onza/docs");
            }
            if matches!(brand, Brand::Onza | Brand::Orkalio) && path.ends_with(".ae") {
                // Imports are resolved relative to the importing module by the loader.
                let ext_quote = format!(".{}\"", brand.extension());
                source = source
                    .split_inclusive('\n')
                    .map(|line| {
                        if line.starts_with("import ") && line.trim_end().ends_with(&ext_quote) {
                            line.replacen(&ext_quote, "\"", 1)
                        } else {
                            line.to_owned()
                        }
                    })
                    .collect();
            }
            let source = source
                .replace("{{NAME}}", name)
                .replace("{{TITLE}}", &title);
            (brand.text(path), source)
        })
        .collect();
    ProjectPlan {
        dir: dir.to_owned(),
        spanish,
        files,
        brand,
        starter,
    }
}

pub fn scaffold_project(
    target_dir: &Path,
    project_name: &str,
    template: ProjectTemplate,
) -> Result<Vec<PathBuf>, String> {
    plan_project(target_dir, project_name, template, false)?.write()
}

pub fn templates_json(language: usize, brand: Brand) -> Json {
    Json::Arr(
        STARTERS
            .iter()
            .map(|s| {
                Json::obj(vec![
                    ("name", Json::s(s.name)),
                    ("summary", Json::s(brand.text(s.summary[language]))),
                    ("entry", Json::s(brand.text(s.entry()))),
                    ("edit", Json::s(brand.text(s.edit))),
                    ("target", s.target.map(Json::s).unwrap_or(Json::Null)),
                    (
                        "preview",
                        s.preview
                            .map(|p| {
                                Json::s(if brand == Brand::Onza {
                                    p.replace("/_orkalio/", "/_onza/")
                                } else {
                                    p.to_owned()
                                })
                            })
                            .unwrap_or(Json::Null),
                    ),
                    (
                        "example",
                        Json::s(format!("{} new {} demo", brand.binary(), s.name)),
                    ),
                ])
            })
            .collect(),
    )
}
