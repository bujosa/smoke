//! Source formats and command names. Render only templates owned by the compiler.
use std::path::Path;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum Brand {
    #[default]
    Aether,
    Toco,
    Orkalio,
    Onza,
    Smoke,
    // Read existing local previews. There is no global 'orca' executable or editor association.
    OrcaPreview,
}

impl Brand {
    /// The current name first, then every earlier one. Projects written under any of them still work.
    pub const CURRENT: [Self; 5] = [
        Self::Smoke,
        Self::Onza,
        Self::Orkalio,
        Self::Toco,
        Self::Aether,
    ];

    pub fn binary(self) -> &'static str {
        match self {
            Self::Aether => "aether",
            Self::Toco => "toco",
            Self::Orkalio => "orkalio",
            Self::Onza => "onza",
            Self::Smoke => "smoke",
            Self::OrcaPreview => "orca",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Aether => "Aether",
            Self::Toco => "Toco",
            Self::Orkalio => "Orkalio",
            Self::Onza => "Onza",
            Self::Smoke => "Smoke",
            Self::OrcaPreview => "Orca",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Aether => "ae",
            Self::Orkalio => "oki",
            Self::Onza => "oz",
            _ => self.binary(),
        }
    }

    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Smoke => &["smoke"],
            Self::Onza => &["oz", "onza"],
            Self::Orkalio => &["oki"],
            Self::Toco => &["toco"],
            Self::Aether => &["ae"],
            Self::OrcaPreview => &["orca"],
        }
    }

    pub fn manifest(self) -> &'static str {
        match self {
            Self::Aether => "aether.json",
            Self::Toco => "toco.json",
            Self::Orkalio => "orkalio.json",
            Self::Onza => "onza.json",
            Self::Smoke => "smoke.json",
            Self::OrcaPreview => "orca.json",
        }
    }

    pub fn from_manifest(path: &Path) -> Option<Self> {
        Self::CURRENT
            .into_iter()
            .chain([Self::OrcaPreview])
            .find(|b| path.ends_with(b.manifest()))
    }

    pub fn from_source(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        Self::CURRENT
            .into_iter()
            .chain([Self::OrcaPreview])
            .find(|b| b.extensions().contains(&ext))
    }

    pub fn for_program(program: &crate::ast::Program) -> Self {
        program
            .modules
            .first()
            .and_then(|module| Self::from_source(Path::new(&module.name)))
            .unwrap_or_default()
    }

    /// Prefix of the built-in routes, such as `/_smoke/docs`.
    pub fn routes(self) -> &'static str {
        match self {
            Self::Smoke => "/_smoke/",
            Self::Onza => "/_onza/",
            _ => "/_orkalio/",
        }
    }

    /// Whether this name came after the console runner and the shorter imports.
    pub fn modern(self) -> bool {
        matches!(self, Self::Smoke | Self::Onza | Self::Orkalio)
    }

    pub fn compiler_label(self) -> String {
        format!("{} v{}", self.title(), env!("CARGO_PKG_VERSION"))
    }

    pub fn entry(self, library: bool) -> String {
        let stem = if library { "src/lib" } else { "app" };
        format!("{stem}.{}", self.extension())
    }

    // Prefer the importing module's own suffix. Only a preview can implicitly import .orca.
    pub fn candidates(self) -> impl Iterator<Item = Self> {
        std::iter::once(self).chain(Self::CURRENT.into_iter().filter(move |b| *b != self))
    }

    pub fn text(self, source: &str) -> String {
        if self == Self::Aether {
            return source.to_owned();
        }
        let bin = self.binary();
        let text = source
            .replace("Aether", self.title())
            .replace("aether ", &format!("{bin} "))
            .replace("aether.json", self.manifest())
            .replace("aether.lock", &format!("{bin}.lock"))
            .replace("aether_", &format!("{bin}_"))
            .replace("```aether\n", &format!("```{bin}\n"));
        // Preserve internal paths such as .aether-dev and /_aether/docs.
        let mut out = String::with_capacity(text.len());
        let mut from = 0;
        for (index, _) in text.match_indices(".ae") {
            if !text[index + 3..].starts_with(char::is_alphanumeric) {
                out.push_str(&text[from..index]);
                out.push('.');
                out.push_str(self.extension());
                from = index + 3;
            }
        }
        out.push_str(&text[from..]);
        out
    }
}
