//! One command catalog drives help, option validation and project entry selection.
use super::brand;
use aether::{
    brand::Brand,
    checker::{closest_match, ui_prop_allowed_values, ui_prop_type_name, UI_COMPONENTS},
    json_parse::{parse_json, JsonVal},
    project::{build_target, discover},
    scaffold::{templates_json, STARTERS},
    style::Style,
};
use aether::{codegen::BuildTarget, json::Json};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy)]
enum Input {
    Project,
    Name,
    Generator,
    Package,
    OptionalQuery,
    Directory,
    Nothing,
}
use Input::*;

struct Command {
    name: &'static str,
    input: Input,
    summary: [&'static str; 2],
    options: &'static [&'static str],
    example: &'static str,
}

const fn command(
    name: &'static str,
    input: Input,
    en: &'static str,
    es: &'static str,
    options: &'static [&'static str],
    example: &'static str,
) -> Command {
    Command {
        name,
        input,
        summary: [en, es],
        options,
        example,
    }
}

const JSON: &[&str] = &["--json"];
// Each option is the exact spelling followed by its value hint, if it takes a value.
#[rustfmt::skip]
const GROUPS: &[([&str; 2], &[Command])] = &[
    (["Get started", "Primeros pasos"], &[
        command("new", Name, "Create an app or package", "Crea una app o un paquete",
            &["--template name", "--list", "--dry-run", "--es", "--json"], "new api catalog"),
        command("run", Project, "Run a console program or start the app server", "Ejecuta un programa de consola o inicia el servidor de la app",
            &["--port 3000", "--target bin|c|native"], "run hola.ae"),
        command("dev", Project, "Start a local server with live reload", "Inicia el servidor local con recarga automática",
            &["--port 3000"], "dev --port 4000"),
        command("check", Project, "Find errors without running the app", "Busca errores sin ejecutar la app", &["--json"], "check"),
        command("test", Project, "Run the tests in your code", "Ejecuta las pruebas del proyecto", &["--filter pattern", "--watch", "--target appkit", "--json"], "test --filter auth"),
        command("repl", Nothing, "Start an interactive Smoke REPL", "Inicia un REPL interactivo de Smoke", &[], "repl"),
        command("build", Project, "Compile your app into dist/", "Compila la app en dist/",
            &["--target all|auto|web|server|mobile|edge|console|native|c|zig|wasm|bin|desktop|appkit|html|postgres|mysql|mariadb|mongo", "--out dist", "--minify", "--json"], "build --target web"),
        command("video", Project, "Render one Canvas or Landscape to MP4", "Graba un Canvas o Landscape en MP4",
            &["--out dist/video.mp4", "--audio track.mp3", "--json"], "video app.ae --out clip.mp4"),
        command("verify", Project, "Check, test and build a project", "Verifica, prueba y compila el proyecto",
            &["--target all|auto|web|server|mobile|edge|console|native|c|zig|wasm|bin|desktop|appkit|html|postgres|mysql|mariadb|mongo", "--out dist", "--minify", "--json"], "verify --minify"),
        command("doctor", Nothing, "Check local runtimes", "Comprueba si tienes Bun o Node", &["--es", "--json"], "doctor"),
    ]),
    (["Work with code", "Código"], &[
        command("generate", Generator, "Add a model, service, view or CRUD module", "Agrega un modelo, servicio, vista o CRUD",
            &["--dry-run", "--json"], "generate crud Product --dry-run"),
        command("fmt", Project, "Preview formatting or write it with -w", "Muestra el formato o guárdalo con -w",
            &["--write", "-w", "--check"], "fmt --check"),
        command("eject", Project, "Print the source behind an app block, or keep it with --write", "Muestra el código de un bloque app o quédatelo con --write",
            &["--write"], "eject --write"),
        command("fix", Project, "Apply compiler fixes in place", "Aplica correcciones en el archivo", JSON, "fix app.ae"),
        command("outline", Project, "List what the project defines", "Lista las definiciones del proyecto", JSON, "outline"),
        command("bench", Project, "Measure compile time and output sizes", "Mide tiempos y tamaños",
            &["--iterations 10", "--json"], "bench --iterations 5"),
    ]),
    (["API and data", "API y datos"], &[
        command("openapi", Project, "Export the HTTP API as OpenAPI", "Exporta la API en formato OpenAPI",
            &["--out file"], "openapi --out openapi.json"),
        command("schema", Project, "Export a model or enum as JSON Schema", "Exporta un modelo o enum como JSON Schema",
            &["--model name", "--out file"], "schema --model Note"),
        command("migrate", Project, "Generate SQL/MongoDB schemas or compare two versions", "Genera esquemas SQL/MongoDB o compara dos versiones",
            &["--from old.ae", "--dialect sqlite|postgres|mysql|mariadb|mongo", "--out path", "--json"], "migrate --from old.ae --json"),
        command("sdk", Project, "Generate a typed client", "Genera un cliente tipado",
            &["--lang ts|python", "--out path"], "sdk --lang python --out sdk"),
        command("deploy", Project, "Generate deployment files locally", "Genera archivos de despliegue locales",
            &["--out deploy", "--name app", "--native", "--json"], "deploy --native --out deploy"),
    ]),
    (["Packages", "Paquetes"], &[
        command("add", Package, "Add a dependency from a folder, Git or registry (local/HTTP)", "Agrega una dependencia desde una carpeta, Git o registro (local/HTTP)",
            &["--path dir", "--git url", "--registry dir|url", "--version x.y.z", "--rev ref", "--tag tag", "--branch branch", "--permissions a,b", "--dir project"], "add utils --path ../utils"),
        command("install", Directory, "Restore project dependencies", "Instala las dependencias del proyecto", &[], "install"),
        command("pkg search", OptionalQuery, "Search packages in a local or HTTP registry", "Busca paquetes en un registro local o HTTP",
            &["--registry dir|url", "--json"], "pkg search money"),
        command("pkg info", Package, "Show permissions, versions, and integrity for a package", "Muestra permisos, versiones e integridad de un paquete",
            &["--registry dir|url", "--json"], "pkg info smoke-money"),
        command("pkg audit", Directory, "Check dependency permissions and integrity", "Revisa permisos e integridad de las dependencias", &["--locked", "--json"], "pkg audit --json"),
        command("pkg publish", Directory, "Save a version to a local registry", "Guarda una versión en un registro local",
            &["--registry dir"], "pkg publish utils --registry ./registry"),
        command("pkg pack", Directory, "Create a package archive", "Empaqueta la biblioteca",
            &["--out file.tar.gz", "--dry-run", "--json"], "pkg pack --dry-run"),
    ]),
    (["Editors and agents", "Editores y agentes"], &[
        command("spec", Nothing, "Read the language reference", "Consulta la referencia del lenguaje", &["--core", "--fullstack", "--service", "--ui"], "spec --fullstack"),
        command("context", Project, "Summarize the project for an agent", "Resume el proyecto para un agente", JSON, "context --json"),
        command("lsp", Nothing, "Start the editor server over stdio", "Inicia el servidor del editor por stdio", &[], "lsp"),
        command("mcp", Nothing, "Start the MCP server over stdio", "Inicia el servidor MCP por stdio", &[], "mcp"),
    ]),
];

fn available(cmd: &Command) -> bool {
    cmd.name != "run" || brand().modern()
}

fn commands() -> impl Iterator<Item = &'static Command> {
    GROUPS
        .iter()
        .flat_map(|(_, group)| group.iter())
        .filter(|cmd| available(cmd))
}

fn help_json(language: usize, topic: Option<&str>) {
    let entries = commands()
        .filter(|cmd| match topic {
            Some("pkg") => cmd.name.starts_with("pkg "),
            Some(name) => cmd.name == name,
            None => true,
        })
        .map(|cmd| {
            let options = cmd
                .options
                .iter()
                .map(|opt| Json::s(brand().text(opt)))
                .collect();
            let mut fields = vec![
                ("name", Json::s(cmd.name)),
                ("summary", Json::s(cmd.summary[language])),
                ("input", Json::s(brand().text(cmd.input.usage().trim()))),
                ("options", Json::Arr(options)),
                (
                    "example",
                    Json::s(format!(
                        "{} {}",
                        brand().binary(),
                        brand().text(cmd.example)
                    )),
                ),
            ];
            if cmd.name == "new" {
                fields.push(("templates", templates_json(language, brand())));
            }
            Json::obj(fields)
        })
        .collect();
    println!(
        "{}",
        Json::obj(vec![
            ("version", Json::s(env!("CARGO_PKG_VERSION"))),
            ("commands", Json::Arr(entries)),
        ])
        .to_pretty()
    );
}

fn ui_help(component: Option<&str>, language: usize, json: bool) -> Result<(), String> {
    let mut items = UI_COMPONENTS
        .iter()
        .filter(|(name, _)| component.map_or(true, |query| name.eq_ignore_ascii_case(query)))
        .peekable();
    if items.peek().is_none() {
        let query = component.unwrap_or_default();
        let hint = suggest(query, UI_COMPONENTS.iter().map(|(tag, _)| *tag));
        return Err(format!(
            "Unknown component '{query}'.{hint} Try 'aether help ui'."
        ));
    }
    if json {
        let components = items
            .map(|(tag, props)| {
                let details: Vec<(String, Json)> = props
                    .iter()
                    .map(|prop| {
                        let mut fields =
                            vec![("type".to_string(), Json::s(ui_prop_type_name(tag, prop)))];
                        if let Some(vals) = ui_prop_allowed_values(tag, prop) {
                            fields.push((
                                "values".to_string(),
                                Json::Arr(vals.iter().map(|v| Json::s(*v)).collect()),
                            ));
                        }
                        ((*prop).to_string(), Json::Obj(fields))
                    })
                    .collect();
                Json::obj(vec![
                    ("name", Json::s(*tag)),
                    (
                        "props",
                        Json::Arr(props.iter().map(|prop| Json::s(*prop)).collect()),
                    ),
                    ("prop_details", Json::Obj(details)),
                ])
            })
            .collect();
        println!(
            "{}",
            Json::obj(vec![("components", Json::Arr(components))]).to_pretty()
        );
    } else if component.is_some() {
        for (name, props) in items {
            let formatted: Vec<String> = props
                .iter()
                .map(|prop| {
                    if let Some(vals) = ui_prop_allowed_values(name, prop) {
                        format!("{prop}: \"{}\"", vals.join("\" | \""))
                    } else {
                        format!("{prop}: {}", ui_prop_type_name(name, prop))
                    }
                })
                .collect();
            println!(
                "{name}\n{}\n  {}",
                ["Accepted properties", "Propiedades disponibles"][language],
                formatted.join("\n  ")
            );
            if *name == "Page" {
                let example = [
                    "Shared theme for web, macOS, iOS and Android",
                    "Tema compartido para web, macOS, iOS y Android",
                ][language];
                println!("\n{example}\n  theme Alba {{ primary: \"#124951\" radius: 18 }}\n  Page(theme: \"Alba\") {{ Heading(\"Orilla\") }}");
                println!("\n  {} context --json", brand().binary());
            } else if *name == "Canvas" {
                println!("\n  Canvas(width: 960, height: 540, duration: 4000, fps: 30) {{\n    Circle(x: 80 + progress * 800, y: 270, radius: 32)\n  }}");
                println!("{}", ["Inside Canvas use frame_ms, seconds and progress. Draw Circle, Rect, Line, Shape, Particles or Shader.", "Dentro de Canvas usa frame_ms, seconds y progress. Dibuja con Circle, Rect, Line, Shape, Particles o Shader."][language]);
                println!(
                    "  {} video app.{} --out clip.mp4",
                    brand().binary(),
                    brand().extension()
                );
            } else if *name == "Shader" {
                println!(
                    r##"
  Canvas() {{
    Shader(field: 0.5 + 0.5 * math.sin(6 * u + 2 * math.pi() * progress),
      color: "#100F42", accent: "#66EFCD")
  }}"##
                );
                println!("{}", ["u goes left to right and v goes top to bottom. Use field or a preset kind (aurora, plasma, ocean).", "u va de izquierda a derecha y v de arriba abajo. Usa field o elige un efecto con kind (aurora, plasma, ocean)."][language]);
            } else if *name == "Particles" {
                println!("\n  Canvas() {{ Particles(kind: \"snow\", count: 120, seed: 42) }}");
                println!(
                    "{}",
                    [
                        "Choose snow, rain, stars or sparks. Set count from 0 to 2000.",
                        "Elige snow, rain, stars o sparks. Usa count entre 0 y 2000."
                    ][language]
                );
            } else if *name == "Landscape" {
                println!("\n  Landscape(sky: \"aurora\", terrain: \"fjord\", wind: 42)");
                println!("{}", [
                    "Choose aurora, night or dawn over fjord, islands or open sea (open). Set time in ms to freeze a frame (0–20000).",
                    "Elige aurora, night o dawn sobre fjord, islands u open. Fija time en ms para detenerte en un fotograma (0–20000)."
                ][language]);
                println!("  {} build --target html --minify", brand().binary());
            } else if *name == "Motion" {
                println!(
                    "\n{}\n  {}",
                    ["Effects", "Efectos"][language],
                    aether::theme::MOTION_EFFECTS.join(", ")
                );
                println!("{}", ["Motion() inherits the page theme. Explicit options override its effect or duration.", "Motion() hereda el tema de la página. Puedes cambiar el efecto o la duración en cada elemento."][language]);
            }
        }
    } else {
        println!(
            "{}\n",
            ["UI components", "Componentes de interfaz"][language]
        );
        let mut names: Vec<_> = items.map(|(name, _)| *name).collect();
        names.sort_unstable();
        for group in names.chunks(5) {
            if let Some((last, rest)) = group.split_last() {
                print!("  ");
                for name in rest {
                    print!("{name:14}");
                }
                println!("{last}");
            }
        }
        println!("\n  {} help ui Button", brand().binary());
    }
    Ok(())
}

fn help(language: usize, full: bool, packages: bool, json: bool) {
    if json {
        return help_json(language, packages.then_some("pkg"));
    }
    let style = Style::stdout();
    let title = format!("{} {}", brand().title(), env!("CARGO_PKG_VERSION"));
    if !style.is_plain() && !packages && brand() == Brand::Smoke {
        let tagline = ["See it before it burns.", "Míralo antes de que se queme."][language];
        println!(
            "{}",
            style.mark(&[style.strong(&title), style.faint(tagline)])
        );
    } else {
        println!("{title}\n");
    }
    if !packages {
        println!(
            "{}\n  {bin} new hello\n  cd hello\n  {bin} dev\n",
            ["Create your first app", "Crea tu primera app"][language],
            bin = brand().binary()
        );
        println!(
            "{}\n",
            brand().text([
                "Open http://localhost:3000 and edit src/views.ae. Stop with Ctrl+C.",
                "Abre http://localhost:3000 y edita src/views.ae. Detén el servidor con Ctrl+C."
            ][language])
        );
    }
    for (label, group) in GROUPS {
        if packages && label[0] != "Packages" {
            continue;
        }
        println!("{}", style.strong(label[language]));
        for cmd in group.iter().filter(|cmd| available(cmd)) {
            let name = style.strong(&format!("{:12}", cmd.name));
            println!("  {name} {}", cmd.summary[language]);
        }
        println!();
        if !full {
            break;
        }
    }
    if full && !packages {
        println!(
            "{}   {} help ui Button",
            ["UI properties", "Propiedades de interfaz"][language],
            brand().binary()
        );
    }
    println!(
        "{}",
        brand().text([
            "All commands: aether help    Examples: aether help build    Español: aether help --es",
            "Todos los comandos: aether help --es    Ejemplos: aether help build --es"
        ][language])
    );
}

impl Input {
    fn usage(self) -> &'static str {
        match self {
            Project => " [file.ae]",
            Name => " [template] <name>",
            Generator => " <model|service|view|crud> <Name>",
            Package => " <package>",
            OptionalQuery => " [query]",
            Directory => " [dir]",
            Nothing => "",
        }
    }
}

pub fn print_templates(language: usize) {
    println!(
        "\n{}",
        ["Choose a template", "Elige una plantilla"][language]
    );
    for starter in STARTERS {
        println!(
            "  {:12} {}",
            starter.name,
            brand().text(starter.summary[language])
        );
    }
    println!(
        "{}",
        brand()
            .text("\n  aether new endpoint hello\n  aether new web demo\n  aether new api catalog\n  aether new routines demo")
    );
}

fn command_help(cmd: &Command, language: usize) {
    println!(
        "{}\n\n  {} {}{}",
        cmd.summary[language],
        brand().binary(),
        cmd.name,
        brand().text(cmd.input.usage())
    );
    for opt in cmd.options {
        if *opt == "--core" {
            println!(
                "    {opt} ({})",
                [
                    "the language only, without UI, APIs and tools",
                    "solo el lenguaje, sin interfaz, APIs ni herramientas"
                ][language]
            );
        } else if *opt == "--fullstack" {
            println!(
                "    {opt} ({})",
                [
                    "core rules, services, backend APIs and UI views (without animation/CLI)",
                    "reglas, servicios, APIs de backend y vistas UI (sin animación ni CLI)"
                ][language]
            );
        } else if *opt == "--service" {
            println!(
                "    {opt} ({})",
                [
                    "core rules, declarations and backend APIs (without UI or CLI)",
                    "reglas, declaraciones y APIs de backend (sin UI ni CLI)"
                ][language]
            );
        } else if *opt == "--ui" {
            println!(
                "    {opt} ({})",
                [
                    "views, UI primitives, prop tokens, themes and animation",
                    "vistas, componentes UI, tokens de props, temas y animación"
                ][language]
            );
        } else if opt.starts_with("--model ") {
            println!("    {opt} ({})", ["required", "obligatorio"][language]);
        } else {
            println!("    {}", brand().text(opt));
        }
    }
    let note = match cmd.name {
        "new" => Some(["Use --list to see all templates and --dry-run to preview files. A name alone creates a fullstack app.",
            "Usa --list para ver las plantillas y --dry-run para revisar los archivos. Un nombre sin plantilla crea una app fullstack."]),
        "video" => Some(["Runs a local drawing using Node, @napi-rs/canvas and FFmpeg. The input must be trusted. Choose a new .mp4 file. Without --audio the video is silent. With --audio, a local file is encoded as AAC and cut or padded with silence to the length of the drawing.", "Ejecuta un dibujo local con Node, @napi-rs/canvas y FFmpeg. Usa código de confianza y elige un archivo .mp4 nuevo. Sin --audio el vídeo no tiene sonido. Con --audio, un archivo local se codifica en AAC y se recorta o se completa con silencio hasta la duración del dibujo."]),
        "build" => Some(["Build uses the project target if set. Override it with --target. The all target includes server, web and mobile.",
            "Se usa el destino del proyecto si está definido. Elige otro con --target. El destino all incluye servidor, web y móvil."]),
        "dev" => Some(["Open http://localhost:3000 by default. Stop with Ctrl+C.",
            "Abre http://localhost:3000 si usas el puerto predeterminado. Detén el servidor con Ctrl+C."]),
        "add" => Some(["Use --path, --git, or --registry with --version. With Git choose at most one of --rev, --tag or --branch.",
            "Elige --path, --git o --registry con --version. Con Git puedes especificar --rev, --tag o --branch."]),
        "pkg audit" => Some(["Add --locked to compare installed direct dependencies with the lockfile without changing it.", "Añade --locked para comparar las dependencias directas instaladas con el archivo de bloqueo sin modificarlo."]),
        "test" => Some(["Use --json for structured test results.", "Usa --json para obtener los resultados estructurados."]),
        _ => None,
    };
    if cmd.name == "new" {
        print_templates(language);
    }
    if let Some(note) = note {
        println!("\n{}", note[language]);
    }
    if matches!(cmd.input, Project) {
        println!(
            "\n{}",
            brand().text([
                "Omit the file to use the entry in aether.json or app.ae in this folder.",
                "Si omites el archivo, se usa la entrada de aether.json o app.ae de esta carpeta."
            ][language])
        );
    }
    println!(
        "\n{}\n  {} {}",
        ["Example", "Ejemplo"][language],
        brand().binary(),
        brand().text(cmd.example)
    );
}

pub struct Args {
    pub name: &'static str,
    pub input: String,
    pub target: BuildTarget,
    pub package: bool,
    pub generator: Option<String>,
    options: BTreeMap<String, String>,
}

impl Args {
    pub fn has(&self, option: &str) -> bool {
        self.options.contains_key(option)
    }

    pub fn value(&self, option: &str) -> Option<&str> {
        self.options.get(option).map(String::as_str)
    }

    pub fn owned(&self, option: &str) -> Option<String> {
        self.options.get(option).cloned()
    }
}

fn suggest<'a>(word: &str, choices: impl Iterator<Item = &'a str>) -> String {
    let names: Vec<_> = choices.map(str::to_owned).collect();
    match closest_match(word, &names) {
        Some(best) => format!(" Did you mean '{best}'?"),
        None => String::new(),
    }
}

pub fn parse(args: &[String]) -> Result<Option<Args>, String> {
    let language = usize::from(args.iter().any(|arg| arg == "--es"));
    let helping = args.first().is_some_and(|a| a == "help")
        || args.iter().any(|a| a == "-h" || a == "--help");
    let json = args.iter().any(|a| a == "--json");
    let mut words = args.iter().map(String::as_str).filter(|a| {
        !(matches!(*a, "-h" | "--help") || (helping && matches!(*a, "--es" | "--json")))
    });
    let Some(mut name) = words.next() else {
        help(language, helping, false, json);
        return Ok(None);
    };
    if name == "help" {
        let Some(topic) = words.next() else {
            help(language, true, false, json);
            return Ok(None);
        };
        name = topic;
    }
    if helping && name == "ui" {
        let component = words.next();
        if let Some(extra) = words.next() {
            return Err(format!(
                "Unexpected argument '{extra}'. Try 'aether help ui Button'."
            ));
        }
        ui_help(component, language, json)?;
        return Ok(None);
    }
    if matches!(name, "--version" | "-v" | "version") {
        println!("{} {}", brand().binary(), env!("CARGO_PKG_VERSION"));
        return Ok(None);
    }
    let subcommand;
    if name == "pkg" {
        let Some(sub) = words.next() else {
            help(language, true, true, json);
            return Ok(None);
        };
        subcommand = format!("pkg {sub}");
        name = &subcommand;
    }
    if helping && name == "run" && !brand().modern() {
        name = "dev";
    }
    let cmd = GROUPS
        .iter()
        .flat_map(|(_, group)| group.iter())
        .find(|c| c.name == name)
        .ok_or_else(|| {
            let hint = suggest(name, commands().map(|c| c.name).chain(["help"]));
            format!("Unknown command '{name}'.{hint} Try 'aether help'.")
        })?;
    if helping {
        if json {
            help_json(language, Some(cmd.name));
        } else {
            command_help(cmd, language);
        }
        return Ok(None);
    }
    let spanish = language == 1 && cmd.name == "new";
    parse_options(cmd, words, spanish).map(Some).map_err(|e| {
        if spanish {
            format!("{e}\nConsulta 'aether help new --es'.")
        } else {
            format!("{e}\nTry 'aether help {name}'.")
        }
    })
}

fn parse_options<'a>(
    cmd: &Command,
    mut words: impl Iterator<Item = &'a str>,
    spanish: bool,
) -> Result<Args, String> {
    let mut input: Option<String> = None;
    let mut options = BTreeMap::new();
    let mut generator = None;
    while let Some(arg) = words.next() {
        if !arg.starts_with('-') {
            if matches!(cmd.input, Nothing) || arg.trim().is_empty() {
                return Err(format!("Unexpected argument '{arg}'."));
            }
            if matches!(cmd.input, Generator) && generator.is_none() {
                generator = Some(arg.to_owned());
                continue;
            }
            if let Some(previous) = input.replace(arg.to_owned()) {
                if cmd.name != "new" || options.contains_key("--template") {
                    return Err(format!("Unexpected argument '{arg}'."));
                }
                options.insert("--template".to_string(), previous);
            }
            continue;
        }
        // Every check is always on. Scripts written for the former strict mode keep working.
        if arg == "--strict" {
            continue;
        }
        let (arg, inline) = match arg.split_once('=') {
            Some((flag, value)) => (flag, Some(value)),
            None => (arg, None),
        };
        let keys = || {
            cmd.options
                .iter()
                .map(|opt| opt.split_once(' ').unwrap_or((opt, "")))
        };
        let Some((key, hint)) = keys().find(|(key, _)| *key == arg) else {
            let suggestion = suggest(arg, keys().map(|(key, _)| key));
            return Err(format!("Unknown option '{arg}'.{suggestion}"));
        };
        let value = if hint.is_empty() {
            if inline.is_some() {
                return Err(format!("'{key}' takes no value."));
            }
            ""
        } else {
            inline
                .or_else(|| words.next())
                .filter(|s| !s.starts_with('-') && (!s.is_empty() || key == "--permissions"))
                .ok_or_else(|| format!("Missing value for {key}. Expected {hint}."))?
        };
        if options.insert(key.to_owned(), value.to_owned()).is_some() {
            return Err(format!("Use '{key}' only once."));
        }
    }
    let mut parsed = Args {
        name: cmd.name,
        input: String::new(),
        target: BuildTarget::All,
        package: false,
        generator,
        options,
    };
    if cmd.name == "new" {
        if parsed.has("--list")
            && (input.is_some() || parsed.has("--template") || parsed.has("--dry-run"))
        {
            return Err(if spanish {
                "Usa 'aether new --list --es' sin nombre de proyecto, --template ni --dry-run."
            } else {
                "Use 'aether new --list' without a project name, --template or --dry-run."
            }
            .into());
        }
        if input.is_none() && !parsed.has("--template") && !parsed.has("--dry-run") {
            parsed.options.insert("--list".into(), String::new());
            return Ok(parsed);
        }
    }
    if let Some(port) = parsed.value("--port") {
        if port.parse::<u16>().unwrap_or_default() == 0 {
            return Err("Choose a port from 1 to 65535, for example --port 3000.".into());
        }
    }
    if let Some(n) = parsed.value("--iterations") {
        if n.parse::<usize>().unwrap_or_default() == 0 {
            return Err("Use a positive number, for example --iterations 10.".into());
        }
    }
    if cmd.name == "schema" && !parsed.has("--model") {
        return Err("Choose a model, for example 'aether schema --model Note'.".into());
    }
    if parsed.has("--check") && (parsed.has("--write") || parsed.has("-w")) {
        return Err("Choose --check to preview changes or --write to save them.".into());
    }
    if cmd.name == "pkg publish" && !parsed.has("--registry") {
        return Err("Choose a local registry directory with --registry.".into());
    }
    if cmd.name == "add" {
        if ["--path", "--git", "--registry"]
            .iter()
            .filter(|k| parsed.has(k))
            .count()
            != 1
        {
            return Err("Choose exactly one source, --path, --git or --registry.".into());
        }
        if parsed.has("--registry") != parsed.has("--version") {
            return Err("Use --registry with an exact --version x.y.z.".into());
        }
        let refs = ["--branch", "--tag", "--rev"]
            .iter()
            .filter(|key| parsed.has(key))
            .count();
        if refs > 1 || (refs == 1 && !parsed.has("--git")) {
            return Err("Use a single --branch, --tag or --rev with --git.".into());
        }
    }
    if let Some(target) = parsed.value("--target") {
        if cmd.name == "test" && target != "appkit" {
            return Err(
                "Use test --target appkit or omit --target for the default test runner.".into(),
            );
        }
        parsed.target = build_target(target)?;
    }
    parsed.input = match (cmd.input, input) {
        (Project, Some(value)) if !Path::new(&value).is_file() => {
            return Err(format!(
                "Cannot find '{value}'. Check the path or omit it to use the project entry."
            ));
        }
        (_, Some(value)) => value,
        (Project, None) => {
            let project = discover(Path::new("."), brand())?;
            let entry = project.file.display().to_string();
            let target = project.target;
            parsed.package = project.package;
            if (matches!(cmd.name, "build" | "verify")
                || (cmd.name == "test" && target.as_deref() == Some("appkit")))
                && !parsed.has("--target")
            {
                if let Some(target) = target {
                    parsed.target = build_target(&target).map_err(|message| {
                        format!(
                            "Invalid target in {}. {message}",
                            aether::package::manifest_path(Path::new(".")).display()
                        )
                    })?;
                }
            }
            entry
        }
        (Name, None) => {
            return Err(if spanish {
                "Indica el nombre del proyecto. Prueba 'aether new api tienda --es'."
            } else {
                "Give your app a name, for example 'aether new hello'."
            }
            .into())
        }
        (Package, None) => {
            return Err(
                "Give the package a name, for example 'aether add utils --path ../utils'.".into(),
            )
        }
        (Generator, None) => {
            return Err(brand().text("Try 'aether generate crud Product --dry-run'."))
        }
        (Directory, None) => ".".into(),
        (OptionalQuery, None) | (Nothing, None) => String::new(),
    };
    Ok(parsed)
}

pub fn human_results(output: &str, style: Style) -> Option<String> {
    let report = parse_json(output).ok()?;
    let mut text = String::new();
    let tests = report.get("results")?.as_arr()?;
    if tests.is_empty() {
        return Some("No tests found. Add a test block to your project.".into());
    }
    for test in tests {
        let name = test.get("name")?.as_str()?;
        if test.get("ok")?.as_bool()? {
            text.push_str(&format!("  {}  {name}\n", style.faint("PASS")));
        } else {
            let error = test.get("error")?.as_str()?.replace('\n', "\n        ");
            text.push_str(&format!(
                "  {}  {}\n        {error}\n",
                style.ember("FAIL"),
                style.strong(name)
            ));
            if let Some(place) = place(test) {
                text.push_str(&format!("        {} {place}\n", style.faint("at")));
            }
        }
        if let Some(logs) = test.get("logs").and_then(|logs| logs.as_arr()) {
            for log in logs {
                for line in log.as_str()?.lines() {
                    text.push_str(&format!("        {line}\n"));
                }
            }
        }
    }
    let failed = report.get("failed")?.as_i64()?;
    Some(format!(
        "{text}\n{} {} passed, {failed} failed",
        style.smoke(failed == 0),
        report.get("passed")?.as_i64()?
    ))
}

/// Where a test failed, in the form that editors and terminals open.
fn place(test: &JsonVal) -> Option<String> {
    let file = test.get("file")?.as_str()?;
    let line = test.get("line")?.as_i64()?;
    let column = test.get("column")?.as_i64()?;
    Some(format!("{file}:{line}:{column}"))
}
