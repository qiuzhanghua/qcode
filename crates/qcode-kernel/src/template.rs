//! Config templates (ADR-0104).
//!
//! A template is **scaffolding, not an overlay**: `qc config init --template X`
//! reads one once and writes an ordinary `config.toml`. After that the template
//! never participates in loading, so upgrading qcode cannot change a user's
//! sandbox boundary behind their back — which is the whole reason this is not a
//! merge layer.
//!
//! Kinds, mirroring the things that are hard to write by hand:
//!
//! - [`Kind::Security`] — `[sandbox]` + `[network]` together. They are one
//!   template because `network = "strict"` is only legal on macOS's
//!   `sandbox-exec`, so "how strict is the network" and "which backend" cannot
//!   be chosen independently.
//! - [`Kind::Llm`] — one provider route. See ADR-0104 §5 for why the built-in
//!   ones reference [`super::config::catalog_entry`] instead of copying it.
//! - [`Kind::Mcp`] — one MCP server (`[[mcp.servers]]` entry).
//! - [`Kind::Skill`] — one skill package (a directory under `skill/`).
//!
//! The files live in `template/` next to this module and are embedded with
//! `rust-embed`: debug builds read them from disk (editing a template needs no
//! rebuild), release builds carry them in the binary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::config::Config;

/// The embedded `template/` directory.
#[derive(rust_embed::Embed)]
#[folder = "template/"]
struct Asset;

/// What a template produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// One `[providers.*]` route.
    Llm,
    /// `[sandbox]` + `[network]` as one self-consistent pair.
    Security,
    /// One `[[mcp.servers]]` entry.
    Mcp,
    /// One skill package (a directory, not a TOML file).
    Skill,
}

impl Kind {
    /// The directory name under `template/`, which is what the path says.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Llm => "llm",
            Self::Security => "security",
            Self::Mcp => "mcp",
            Self::Skill => "skill",
        }
    }

    fn from_dir(dir: &str) -> Option<Self> {
        match dir {
            "llm" => Some(Self::Llm),
            "security" => Some(Self::Security),
            "mcp" => Some(Self::Mcp),
            "skill" => Some(Self::Skill),
            _ => None,
        }
    }

    /// Parse a `--template` argument that spells the kind out, e.g.
    /// `security-landlock` or a bare `landlock` when unambiguous.
    pub fn parse_dir(dir: &str) -> Option<Self> {
        Self::from_dir(dir)
    }
}

/// What a template asks the user for.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Prompt {
    /// Placeholder name, substituted as `${key}` in `[config]`.
    pub key: String,
    /// What to show when asking.
    pub label: String,
    #[serde(default)]
    pub kind: PromptKind,
    /// For [`PromptKind::Secret`]: the environment variable name to write into
    /// the config instead of the secret itself.
    #[serde(default)]
    pub env: Option<String>,
}

/// How a prompt's answer is used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PromptKind {
    /// Never written to `config.toml` — only its environment variable name is.
    #[default]
    Secret,
    /// Substituted verbatim.
    Text,
    /// Expanded (`~`) and substituted.
    Path,
}

/// The `[template]` section.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
struct Meta {
    #[serde(default)]
    title: String,
    #[serde(default)]
    summary: String,
    /// For [`Kind::Llm`]: the catalog route whose facts this template reuses.
    #[serde(default)]
    catalog: Option<String>,
    /// For [`Kind::Llm`]: the package route whose facts this template reuses
    /// (catalog has no entry for it, e.g. `xiaomi-coding`).
    #[serde(default)]
    package: Option<String>,
    /// Optional; when present it must agree with the path (see [`Template::parse`]).
    #[serde(default)]
    kind: Option<Kind>,
    #[serde(default)]
    id: Option<String>,
    /// Operating systems this template applies to. Empty means all of them.
    ///
    /// Some of what a template sets genuinely does not exist on every platform:
    /// `bwrap` is Linux-only, `windows-acl` is Windows-only, and there is no
    /// `network = "strict"` outside macOS. Writing such a config elsewhere
    /// produces a file that loads and then fails at assembly, so the template
    /// says where it belongs instead of leaving that to be discovered.
    #[serde(default)]
    os: Vec<String>,
}

/// A comment emitted into the generated file, optionally only on one OS.
///
/// This is how a template says "this key is a no-op here" without writing a
/// misleading value: Windows does not restrict reads at all, so its
/// `extra_read` grants nothing, and a comment is the only honest way to say so.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Note {
    /// `linux` / `macos` / `windows`; absent means every platform.
    #[serde(default)]
    pub os: Option<String>,
    pub text: String,
}

/// The platform name this build runs on, spelled the way templates spell it.
pub const CURRENT_OS: &str = std::env::consts::OS;

/// The file as written.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
struct Raw {
    template: Meta,
    #[serde(default)]
    prompt: Vec<Prompt>,
    #[serde(default)]
    note: Vec<Note>,
    #[serde(default)]
    config: toml::Table,
}

/// One parsed template.
#[derive(Debug, Clone)]
pub struct Template {
    /// Where it came from: `security/landlock.toml`.
    pub source: String,
    pub kind: Kind,
    pub id: String,
    pub title: String,
    pub summary: String,
    pub catalog: Option<String>,
    pub package: Option<String>,
    pub prompts: Vec<Prompt>,
    /// Operating systems this template applies to; empty means all.
    pub os: Vec<String>,
    /// Platform-conditional comments, rendered into the generated file.
    pub notes: Vec<Note>,
    /// The `[config]` section: what gets written into `config.toml`.
    pub config: toml::Table,
    /// The raw `[config]` region of the source, comments included. Rendering
    /// from this (not from `config`) is what keeps the caveats in the file a
    /// user ends up with — see [`Template::document`].
    config_text: String,
}

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    // The field is `path`, not `source`: `thiserror` treats a field named
    // `source` as the wrapped error and would demand `Error` on a `String`.
    #[error(
        "{}",
        qcode_i18n::trp(
            "kernel.err.template.parse",
            &[.path.to_string(), .error.to_string()]
        )
    )]
    Parse {
        path: String,
        error: Box<toml::de::Error>,
    },
    #[error(
        "{}",
        qcode_i18n::trp(
            "kernel.err.template.invalid",
            &[.path.as_str(), .message.as_str()]
        )
    )]
    Invalid { path: String, message: String },
    #[error(
        "{}",
        qcode_i18n::trp("kernel.err.template.not_found", &[.name.as_str()])
    )]
    NotFound { name: String },
    #[error("{}", qcode_i18n::trp("kernel.err.template.read", &[.path.display().to_string()]))]
    ReadFile { path: PathBuf },
    #[error(
        "{}",
        qcode_i18n::trp(
            "kernel.err.template.parse_json",
            &[.path.to_string(), .error.to_string()]
        )
    )]
    ParseJson {
        path: String,
        error: Box<serde_json::Error>,
    },
    #[error(
        "{}",
        qcode_i18n::trp(
            "kernel.err.template.write",
            &[.path.display().to_string(), .error.to_string()]
        )
    )]
    WriteFile {
        path: PathBuf,
        error: std::io::Error,
    },
}

impl Template {
    /// Parse one embedded file.
    fn parse(path: &str, text: &str) -> Result<Self, TemplateError> {
        let raw: Raw = toml::from_str(text).map_err(|error| TemplateError::Parse {
            path: path.to_string(),
            error: Box::new(error),
        })?;
        let invalid = |message: String| TemplateError::Invalid {
            path: path.to_string(),
            message,
        };

        // Kind and id come from the path, which is the single authority: a
        // directory listing is what `template list` shows, so a file whose
        // `[template]` block disagrees with its own location would be listed
        // under one name and written under another.
        let mut parts = path.split('/');
        let dir = parts.next().unwrap_or_default();
        let file = parts.next().unwrap_or_default();
        if parts.next().is_some() {
            return Err(invalid(
                qcode_i18n::tr("kernel.err.template.nesting").to_string(),
            ));
        }
        let kind = Kind::from_dir(dir).ok_or_else(|| {
            invalid(qcode_i18n::trp(
                "kernel.err.template.unknown_kind",
                &[dir.to_string()],
            ))
        })?;
        let id = file
            .strip_suffix(".toml")
            .ok_or_else(|| invalid(qcode_i18n::tr("kernel.err.template.suffix").to_string()))?
            .to_string();
        if let Some(declared) = raw.template.kind
            && declared != kind
        {
            return Err(invalid(format!(
                "[template] kind = {:?} but the file is under {dir}/",
                declared.as_str(),
            )));
        }
        if let Some(declared) = &raw.template.id
            && *declared != id
        {
            return Err(invalid(format!(
                "[template] id = {declared:?} but the file is named {id}.toml",
            )));
        }
        Ok(Self {
            source: path.to_string(),
            kind,
            id,
            title: raw.template.title,
            summary: raw.template.summary,
            catalog: raw.template.catalog,
            package: raw.template.package,
            prompts: raw.prompt,
            os: raw.template.os,
            notes: raw.note,
            config: raw.config,
            config_text: text.to_string(),
        })
    }

    /// The `[config]` section as the `Config` type a real file parses into, plus
    /// the checks a real file goes through.
    ///
    /// Platform availability is deliberately **not** checked here: a macOS user
    /// asking for the `landlock` template should be able to write it and then be
    /// told clearly that the backend is unavailable, rather than be refused at
    /// the template layer (ADR-0104 §验证3).
    pub fn config(&self) -> Result<Config, TemplateError> {
        let invalid = |message: String| TemplateError::Invalid {
            path: self.source.clone(),
            message,
        };
        // A reference template names the catalog route it reuses; that route
        // must exist, or the generated file's "rest comes from the catalog"
        // promise has nothing to hold on to (ADR-0104 §5). Package references
        // are checked the same way against the package table, which is where
        // routes like `xiaomi-coding` live (catalog has no entry for them).
        if let Some(catalog) = &self.catalog
            && crate::config::catalog_entry(catalog).is_none()
        {
            return Err(invalid(format!(
                "[template] catalog = {catalog:?} is not a built-in route",
            )));
        }
        if let Some(package) = &self.package
            && crate::config::package_entry(package).is_none()
        {
            return Err(invalid(format!(
                "[template] package = {package:?} is not a packaged route",
            )));
        }
        // Typos are silent in serde, so catch them the same way a real file does.
        let unknown = crate::config::unknown_keys(&self.config);
        if !unknown.is_empty() {
            return Err(invalid(qcode_i18n::trp(
                "kernel.err.template.unknown_keys",
                &[unknown.join(", ")],
            )));
        }
        // `Value::to_string` renders inline tables (`{ mode = "x" }`), which is
        // not a TOML document; `to_string_pretty` emits real `[sections]`, so the
        // generated text is exactly what a user would have written by hand.
        let text =
            toml::to_string_pretty(&toml::Value::Table(self.config.clone())).map_err(|error| {
                invalid(qcode_i18n::trp(
                    "kernel.err.template.render",
                    &[error.to_string()],
                ))
            })?;
        let config: Config = toml::from_str(&text).map_err(|error| invalid(format!("{error}")))?;
        config
            .sandbox
            .validate()
            .map_err(|error| invalid(format!("{error}")))?;
        config
            .mcp
            .validate()
            .map_err(|error| invalid(format!("{error}")))?;
        // The one combination that can never assemble, and it is
        // platform-independent: `strict` needs `sandbox-exec`'s Seatbelt profile.
        // Checked here so no template can ship in that state.
        if config.network_plan().strict
            && config.sandbox.mode != qcode_tools::sandbox::SandboxMode::SandboxExec
        {
            return Err(invalid(qcode_i18n::trp(
                "kernel.err.template.strict_mode",
                &[config.sandbox.mode.label().to_string()],
            )));
        }
        Ok(config)
    }

    /// Whether this template is meant for the platform this build runs on.
    ///
    /// An empty `os` means "every platform" — that is the common case (the llm
    /// templates, and `security/none.toml`).
    pub fn applies_here(&self) -> bool {
        self.applies_on(CURRENT_OS)
    }

    /// [`Self::applies_here`] with the platform spelled out, so the rule is
    /// testable for all three platforms from any one of them.
    pub fn applies_on(&self, os: &str) -> bool {
        self.os.is_empty() || self.os.iter().any(|candidate| candidate == os)
    }

    /// The notes that belong in a file generated on `os`, as comment lines.
    fn notes_for(&self, os: &str) -> Vec<&str> {
        self.notes
            .iter()
            .filter(|note| note.os.as_deref().is_none_or(|only| only == os))
            .map(|note| note.text.as_str())
            .collect()
    }

    /// The TOML this template writes into `config.toml`.
    ///
    /// Rendered from the source text rather than from [`Self::config`], because a
    /// parsed [`toml::Table`] has no comments: the caveats are half of what a
    /// template is for (ADR-0104 §7 makes saying the limit mandatory, and §8
    /// makes machine-specific paths comments-only), so re-rendering would strip
    /// exactly the text that keeps a user from misreading the setting.
    ///
    /// Only the `[config]` region — `[template]` and `[[prompt]]` describe the
    /// scaffolding and have no meaning in a real config file.
    pub fn document(&self) -> Result<String, TemplateError> {
        self.document_for(CURRENT_OS)
    }

    /// [`Self::document`] for a named platform. `config init` writes for the
    /// platform it runs on; tests use the others.
    pub fn document_for(&self, os: &str) -> Result<String, TemplateError> {
        let region = config_region(&self.config_text).ok_or_else(|| TemplateError::Invalid {
            path: self.source.clone(),
            message: qcode_i18n::tr("kernel.err.template.no_config_section").to_string(),
        })?;
        // The leading comment block is where a template says what it is and what
        // it cannot do; it belongs at the top of the file the user gets, not only
        // in the repository.
        let mut header = leading_comments(&self.config_text).to_string();
        // Platform notes follow it, because they are the same kind of statement:
        // what this file does and does not do *on this machine*.
        let notes = self.notes_for(os);
        if !notes.is_empty() {
            if !header.is_empty() && !header.ends_with("\n\n") {
                header.push('\n');
            }
            for text in notes {
                header.push_str(&format!("# {text}\n"));
            }
        }
        let body = strip_config_prefix(region);
        Ok(if header.trim().is_empty() {
            body
        } else {
            format!("{header}\n{body}")
        })
    }

    /// The TOML this template writes after its prompts have been answered.
    ///
    /// Text and path answers replace `${key}` in the generated text; a path
    /// answer's `~` is expanded first. Secret answers never land in the file
    /// (ADR-0104 §4) — the `[config]` holds only the environment variable name,
    /// so a template that tried to write `${api_key}` leaves a placeholder
    /// behind, which the check at the end turns into an error instead of a
    /// silently wrong file.
    pub fn substitute(&self, answers: &HashMap<String, String>) -> Result<String, TemplateError> {
        let invalid = |message: String| TemplateError::Invalid {
            path: self.source.clone(),
            message,
        };
        let mut out = self.document()?;
        for prompt in &self.prompts {
            if prompt.kind == PromptKind::Secret {
                continue;
            }
            let key = &prompt.key;
            let value = answers.get(key).ok_or_else(|| {
                invalid(qcode_i18n::trp(
                    "kernel.err.template.missing_answer",
                    &[key.to_string(), format!("{:?}", prompt.kind)],
                ))
            })?;
            let value = if prompt.kind == PromptKind::Path {
                crate::config::expand_tilde(Path::new(value), crate::config::home_dir().as_deref())
            } else {
                PathBuf::from(value)
            };
            out = out.replace(&format!("${{{key}}}"), &value.to_string_lossy());
        }
        if let Some(leftover) = first_placeholder(&out) {
            return Err(invalid(qcode_i18n::trp(
                "kernel.err.template.unresolved",
                &[leftover.as_str()],
            )));
        }
        Ok(out)
    }
}

/// The first `${…}` in `text`, named without the braces, for error messages.
fn first_placeholder(text: &str) -> Option<String> {
    let start = text.find("${")? + 2;
    let end = text[start..].find('}')?;
    Some(text[start..start + end].to_string())
}

/// The comment block at the very top of a template, comments and blank lines
/// only, stopping at the first real content.
///
/// It is the template's own explanation — what this backend is, what it cannot
/// do — and it is prepended to the generated file because that is where a user
/// reads it.
fn leading_comments(text: &str) -> &str {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            offset += line.len();
            continue;
        }
        break;
    }
    &text[..offset]
}

/// The `[config]` region of a template's source, from its first table header to
/// the end of the file.
///
/// Invariant (checked by a test): every `[config…]` header comes **after** all
/// `[template]` / `[[prompt]]` headers. Every shipped template satisfies it,
/// because the config body reads best last, right after the caveats about it.
fn config_region(text: &str) -> Option<&str> {
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        if line.trim_start().starts_with("[config") || line.trim_start().starts_with("[[config") {
            return Some(&text[offset..]);
        }
        offset += line.len();
    }
    None
}

/// Drop the `config` level from table headers: `[config.sandbox]` becomes
/// `[sandbox]`, `[[config.providers.x.models]]` becomes `[[providers.x.models]]`,
/// and a bare `[config]` disappears (its keys are already at the root).
///
/// Only lines that *start* a table are rewritten; a value such as
/// `extra_read = ["~/x"]` starts with a letter and is left alone.
fn strip_config_prefix(region: &str) -> String {
    let mut out = String::with_capacity(region.len());
    for line in region.split_inclusive('\n') {
        if line.trim() == "[config]" {
            continue;
        }
        if let Some(rest) = line.strip_prefix("[[config.") {
            out.push_str("[[");
            out.push_str(rest);
        } else if let Some(rest) = line.strip_prefix("[config.") {
            out.push('[');
            out.push_str(rest);
        } else {
            out.push_str(line);
        }
    }
    out
}

/// Every embedded template, in path order (`llm/` before `security/`, then by id).
///
/// Skill packages are directories (`skill/<name>/SKILL.md` + attachments), not
/// TOML documents, so they are handled by the skill loader and skipped here.
///
/// A parse failure is an error rather than a missing row: a template that does
/// not parse is a shipped defect, and silently omitting it would turn that into
/// "the template does not exist" (ADR-0104 §9).
pub fn all() -> Result<Vec<Template>, TemplateError> {
    let mut names: Vec<PathBuf> = Asset::iter()
        .map(|name| PathBuf::from(name.as_ref()))
        .collect();
    names.sort();
    let mut templates = Vec::with_capacity(names.len());
    for name in names {
        let path = name.to_string_lossy().replace('\\', "/");
        if !path.ends_with(".toml") {
            // A skill package directory; `Skill` templates are not TOML.
            continue;
        }
        let file =
            Asset::get(&path).ok_or_else(|| TemplateError::NotFound { name: path.clone() })?;
        let text =
            std::str::from_utf8(file.data.as_ref()).map_err(|error| TemplateError::Invalid {
                path: path.clone(),
                message: qcode_i18n::trp("kernel.err.template.utf8", &[error.to_string()]),
            })?;
        templates.push(Template::parse(&path, text)?);
    }
    Ok(templates)
}

/// Look one up by id, within a kind.
///
/// A `Skill` lookup resolves against the embedded `skill/<name>/` packages,
/// which are directories, not TOML documents.
pub fn find(kind: Kind, id: &str) -> Result<Template, TemplateError> {
    if kind == Kind::Skill {
        if builtin_skill_names().iter().any(|name| name == id) {
            return Ok(skill_template(id));
        }
        return Err(TemplateError::NotFound {
            name: format!("{}/{id}", kind.as_str()),
        });
    }
    all()?
        .into_iter()
        .find(|template| template.kind == kind && template.id == id)
        .ok_or_else(|| TemplateError::NotFound {
            name: format!("{}/{id}", kind.as_str()),
        })
}

/// The names of every embedded skill package (`template/skill/<name>/`).
///
/// A skill package is a directory (`SKILL.md` + attachments), not a TOML
/// document, so it is not part of [`all`] — these names are what `qc template
/// list` and `qc config init --template skill/<name>` see.
pub fn builtin_skill_names() -> Vec<String> {
    let mut names = Vec::new();
    for path in Asset::iter() {
        let path = path.as_ref().replace('\\', "/");
        let Some(rest) = path.strip_prefix("skill/") else {
            continue;
        };
        let dir = rest.split('/').next().unwrap_or_default();
        if !dir.is_empty() && !names.iter().any(|name| name == dir) {
            names.push(dir.to_string());
        }
    }
    names.sort();
    names
}

/// The listing shape of a built-in skill package (TEMPLATES.md §5.3): enough
/// for `qc template list` / disambiguation, with no `[config]` to render.
fn skill_template(name: &str) -> Template {
    Template {
        source: format!("skill/{name}"),
        kind: Kind::Skill,
        id: name.to_string(),
        title: name.to_string(),
        summary: qcode_i18n::tr("cli.template.skill_summary").into_owned(),
        catalog: None,
        package: None,
        prompts: Vec::new(),
        os: Vec::new(),
        notes: Vec::new(),
        config: toml::Table::new(),
        config_text: String::new(),
    }
}

/// Extract a built-in skill package into a skills root (e.g.
/// `~/.config/qcode/skills/<name>/`), refusing an existing target so a copy
/// the user has edited is never overwritten. Returns the number of files
/// written.
pub fn materialize_builtin_skill(name: &str, dest: &Path) -> Result<usize, TemplateError> {
    let prefix = format!("skill/{name}/");
    let mut files: Vec<(PathBuf, Vec<u8>)> = Asset::iter()
        .map(|path| path.as_ref().replace('\\', "/"))
        .filter(|path| path.starts_with(&prefix))
        .filter_map(|path| {
            let rel = path.strip_prefix(&prefix)?.to_string();
            if rel.is_empty() {
                return None;
            }
            let data = Asset::get(&path)?.data;
            Some((PathBuf::from(rel), data.to_vec()))
        })
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(TemplateError::NotFound {
            name: format!("skill/{name}"),
        });
    }
    if dest.exists() {
        return Err(TemplateError::Invalid {
            path: dest.display().to_string(),
            message: qcode_i18n::trp("kernel.err.template.skill_exists", &[name.to_string()]),
        });
    }
    for (rel, data) in &files {
        let target = dest.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| TemplateError::WriteFile {
                path: parent.to_path_buf(),
                error,
            })?;
        }
        std::fs::write(&target, data).map_err(|error| TemplateError::WriteFile {
            path: target.clone(),
            error,
        })?;
    }
    tracing::info!(dest = %dest.display(), files = files.len(), "materialized built-in skill");
    Ok(files.len())
}

/// Where user-imported templates live, under the data directory (TEMPLATES.md §7).
pub fn imported_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("templates")
}

/// Build a `Template` from a raw document whose `[template]` block names its
/// own kind and id.
///
/// The import path differs from [`Template::parse`]: there the file name is the
/// single authority (a directory listing is what `template list` shows), while
/// an imported file is named by the user and the declared `[template]` kind/id
/// are all we have. Both are required, so a stray file cannot land under a kind
/// or id its author never chose.
fn template_from_raw(path: &Path, raw: Raw) -> Result<Template, TemplateError> {
    let invalid = |message: String| TemplateError::Invalid {
        path: path.display().to_string(),
        message,
    };
    let kind = raw
        .template
        .kind
        .ok_or_else(|| invalid(qcode_i18n::tr("kernel.err.template.no_kind").to_string()))?;
    let id = raw
        .template
        .id
        .clone()
        .filter(|id| !id.is_empty())
        .ok_or_else(|| invalid(qcode_i18n::tr("kernel.err.template.no_id").to_string()))?;
    Ok(Template {
        source: path.display().to_string(),
        kind,
        id,
        title: raw.template.title,
        summary: raw.template.summary,
        catalog: raw.template.catalog,
        package: raw.template.package,
        prompts: raw.prompt,
        os: raw.template.os,
        notes: raw.note,
        config: raw.config.clone(),
        config_text: config_text_of(&raw.config),
    })
}

/// Render a `[config]` table the way [`Template::document`] expects: a single
/// `config` wrapper table so the region starts at `[config…]`.
fn config_text_of(config: &toml::Table) -> String {
    let mut root = toml::Table::new();
    root.insert("config".to_string(), toml::Value::Table(config.clone()));
    toml::to_string_pretty(&toml::Value::Table(root)).unwrap_or_default()
}

/// Parse an imported template from text (TOML).
fn parse_imported(path: &Path, text: &str) -> Result<Template, TemplateError> {
    let raw: Raw = toml::from_str(text).map_err(|error| TemplateError::Parse {
        path: path.display().to_string(),
        error: Box::new(error),
    })?;
    template_from_raw(path, raw)
}

/// The imported templates of one kind, in path order.
///
/// Skill packages are directories handled by the skill loader, so they are not
/// listed here (TEMPLATES.md §5.4). An unparsable file is skipped with a
/// warning, mirroring skill discovery: one broken template must never prevent
/// qcode from starting.
pub fn imported_templates(kind: Kind, data_dir: &Path) -> Vec<Template> {
    let mut out = Vec::new();
    if kind == Kind::Skill {
        return out;
    }
    let dir = imported_dir(data_dir).join(kind.as_str());
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
        .collect();
    paths.sort();
    for path in paths {
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        match parse_imported(&path, &text) {
            Ok(template) => out.push(template),
            Err(error) => tracing::warn!(
                path = %path.display(),
                %error,
                "skipping invalid imported template"
            ),
        }
    }
    out
}

/// Validate and store an imported template file under `<data_dir>/templates/<kind>/<id>.toml`
/// (TEMPLATES.md §8.1). Accepts TOML or JSON; JSON is normalized to TOML on the
/// way in, so everything downstream (list / init / merge) sees one format.
pub fn import_template(path: &Path, data_dir: &Path) -> Result<Template, TemplateError> {
    let text = std::fs::read_to_string(path).map_err(|_error| TemplateError::ReadFile {
        path: path.to_path_buf(),
    })?;
    let is_json = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"));
    let raw: Raw = if is_json {
        serde_json::from_str(&text).map_err(|error| TemplateError::ParseJson {
            path: path.display().to_string(),
            error: Box::new(error),
        })?
    } else {
        toml::from_str(&text).map_err(|error| TemplateError::Parse {
            path: path.display().to_string(),
            error: Box::new(error),
        })?
    };
    let normalized = toml::to_string_pretty(&raw).map_err(|error| TemplateError::Invalid {
        path: path.display().to_string(),
        message: qcode_i18n::trp(
            "kernel.err.template.reserialize",
            &[error.to_string().as_str()],
        ),
    })?;
    let template = template_from_raw(path, raw)?;
    // The template must produce a config that passes the same checks a
    // hand-written file goes through (ADR-0104 §10).
    template.config().map_err(|error| TemplateError::Invalid {
        path: template.source.clone(),
        message: error.to_string(),
    })?;
    reject_plaintext_secrets(&template.config)?;
    let dir = imported_dir(data_dir).join(template.kind.as_str());
    std::fs::create_dir_all(&dir).map_err(|error| TemplateError::WriteFile {
        path: dir.clone(),
        error,
    })?;
    let dest = dir.join(format!("{}.toml", template.id));
    std::fs::write(&dest, normalized).map_err(|error| TemplateError::WriteFile {
        path: dest.clone(),
        error,
    })?;
    tracing::info!(
        dest = %dest.display(),
        kind = template.kind.as_str(),
        id = %template.id,
        "imported template"
    );
    Ok(template)
}

/// Import a skill directory (a `SKILL.md` package, TEMPLATES.md §5.3) into
/// `<data_dir>/skills/imported/<name>/`, where skill discovery picks it up
/// (`SkillSource::Imported`).
///
/// Only a directory import is supported today; `.zip` / `.tar.gz` archives are
/// a documented follow-up. An existing import of the same name is refused — the
/// skill loader already makes later roots win, so silently overwriting a copy
/// the user may have edited would lose work.
pub fn import_skill_dir(src: &Path, data_dir: &Path) -> Result<String, TemplateError> {
    let invalid = |message: String| TemplateError::Invalid {
        path: src.display().to_string(),
        message,
    };
    let skill_file = src.join(qcode_tools::skills::SKILL_FILE);
    if !src.is_dir() || !skill_file.is_file() {
        return Err(invalid(qcode_i18n::trp(
            "kernel.err.template.skill_dir",
            &[qcode_tools::skills::SKILL_FILE],
        )));
    }
    // The skill loader requires the directory name to equal the frontmatter
    // `name` (skills.rs `Skill::load`), so the target directory is named after
    // the frontmatter, falling back to the source directory name.
    let name = std::fs::read_to_string(&skill_file)
        .ok()
        .and_then(|text| skill_name_from_frontmatter(&text))
        .or_else(|| {
            src.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .filter(|name| !name.is_empty())
        .ok_or_else(|| invalid(qcode_i18n::tr("kernel.err.template.no_name").to_string()))?;
    let dest = data_dir.join("skills").join("imported").join(&name);
    if dest.exists() {
        return Err(TemplateError::Invalid {
            path: dest.display().to_string(),
            message: qcode_i18n::trp("kernel.err.template.skill_exists", &[name]),
        });
    }
    std::fs::create_dir_all(&dest).map_err(|error| TemplateError::WriteFile {
        path: dest.clone(),
        error,
    })?;
    copy_dir(src, &dest).map_err(|error| TemplateError::WriteFile {
        path: dest.clone(),
        error,
    })?;
    tracing::info!(dest = %dest.display(), "imported skill");
    Ok(name)
}

/// Import a skill **archive** (`.zip` or `.tar.gz`, TEMPLATES.md §5.3) into
/// `<data_dir>/skills/imported/<name>/`.
///
/// The archive is extracted to a temporary directory first, then reuses
/// [`import_skill_dir`] for validation, naming and the final copy — so a
/// traversal attempt or a missing `SKILL.md` can never leave a half-written
/// package behind. Symlinks and hard links are refused outright.
pub fn import_skill_archive(path: &Path, data_dir: &Path) -> Result<String, TemplateError> {
    let fname = path
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let temp = tempfile::tempdir().map_err(|error| TemplateError::WriteFile {
        path: std::env::temp_dir(),
        error,
    })?;
    if fname.ends_with(".zip") {
        extract_zip(path, temp.path())?;
    } else if fname.ends_with(".tar.gz") || fname.ends_with(".tgz") {
        extract_tar_gz(path, temp.path())?;
    } else {
        return Err(TemplateError::Invalid {
            path: path.display().to_string(),
            message: qcode_i18n::trp("kernel.err.template.archive_unsupported", &[fname]),
        });
    }
    let package_dir = locate_skill_package(temp.path())?;
    import_skill_dir(&package_dir, data_dir)
}

/// Extract a `.zip` archive into `dest`, refusing path traversal and links.
fn extract_zip(path: &Path, dest: &Path) -> Result<(), TemplateError> {
    let file = std::fs::File::open(path).map_err(|_error| TemplateError::ReadFile {
        path: path.to_path_buf(),
    })?;
    let mut archive = zip::ZipArchive::new(file).map_err(|error| TemplateError::Invalid {
        path: path.display().to_string(),
        message: qcode_i18n::trp(
            "kernel.err.template.zip_archive",
            &[error.to_string().as_str()],
        ),
    })?;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|error| TemplateError::Invalid {
                path: path.display().to_string(),
                message: qcode_i18n::trp(
                    "kernel.err.template.zip_entry",
                    &[error.to_string().as_str()],
                ),
            })?;
        // `zip` 9 took `name` from `&str` to `Result<Cow<str>, _>` (encoding
        // errors are reported instead of decoded lossily). Resolve it once: the
        // entry name is needed for the path and the symlink error, nothing else.
        let name = entry
            .name()
            .map_err(|error| TemplateError::Invalid {
                path: path.display().to_string(),
                message: qcode_i18n::trp(
                    "kernel.err.template.zip_entry",
                    &[error.to_string().as_str()],
                ),
            })?
            .to_string();
        let target = sanitize_archive_path(&name, dest)?;
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| TemplateError::WriteFile {
                path: target.clone(),
                error,
            })?;
            continue;
        }
        if entry
            .unix_mode()
            .map(|mode| (mode & 0o170000) == 0o120000)
            .unwrap_or(false)
        {
            return Err(TemplateError::Invalid {
                path: path.display().to_string(),
                message: qcode_i18n::trp("kernel.err.template.archive_symlink", &[name.as_str()]),
            });
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| TemplateError::WriteFile {
                path: parent.to_path_buf(),
                error,
            })?;
        }
        let mut out = std::fs::File::create(&target).map_err(|error| TemplateError::WriteFile {
            path: target.clone(),
            error,
        })?;
        std::io::copy(&mut entry, &mut out).map_err(|error| TemplateError::WriteFile {
            path: target.clone(),
            error,
        })?;
    }
    Ok(())
}

/// Extract a `.tar.gz` archive into `dest`, refusing path traversal and links.
fn extract_tar_gz(path: &Path, dest: &Path) -> Result<(), TemplateError> {
    let file = std::fs::File::open(path).map_err(|_error| TemplateError::ReadFile {
        path: path.to_path_buf(),
    })?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    for entry in archive.entries().map_err(|error| TemplateError::Invalid {
        path: path.display().to_string(),
        message: qcode_i18n::trp(
            "kernel.err.template.tar_archive",
            &[error.to_string().as_str()],
        ),
    })? {
        let mut entry = entry.map_err(|error| TemplateError::Invalid {
            path: path.display().to_string(),
            message: qcode_i18n::trp(
                "kernel.err.template.tar_entry",
                &[error.to_string().as_str()],
            ),
        })?;
        let ty = entry.header().entry_type();
        if ty.is_symlink() || ty.is_hard_link() {
            return Err(TemplateError::Invalid {
                path: path.display().to_string(),
                message: qcode_i18n::trp(
                    "kernel.err.template.archive_symlink",
                    &[entry
                        .path()
                        .map(|p| p.to_string_lossy().into_owned())
                        .unwrap_or_default()],
                ),
            });
        }
        let rel = entry
            .path()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let target = sanitize_archive_path(&rel, dest)?;
        if ty.is_dir() {
            std::fs::create_dir_all(&target).map_err(|error| TemplateError::WriteFile {
                path: target.clone(),
                error,
            })?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|error| TemplateError::WriteFile {
                path: parent.to_path_buf(),
                error,
            })?;
        }
        entry
            .unpack(&target)
            .map_err(|error| TemplateError::WriteFile {
                path: target.clone(),
                error,
            })?;
    }
    Ok(())
}

/// Resolve an archive member name against `dest`, refusing anything that
/// escapes it: absolute paths, `..` components, and Windows drive letters.
fn sanitize_archive_path(name: &str, dest: &Path) -> Result<PathBuf, TemplateError> {
    let normalized = name.replace('\\', "/");
    let rel = Path::new(&normalized);
    if rel.is_absolute()
        || normalized.split('/').any(|component| component == "..")
        || normalized
            .split('/')
            .next()
            .is_some_and(|first| first.len() == 2 && first.as_bytes()[1] == b':')
    {
        return Err(TemplateError::Invalid {
            path: name.to_string(),
            message: qcode_i18n::tr("kernel.err.template.archive_traversal").into_owned(),
        });
    }
    let target = dest.join(rel);
    if !target.starts_with(dest) {
        return Err(TemplateError::Invalid {
            path: name.to_string(),
            message: qcode_i18n::tr("kernel.err.template.archive_traversal").into_owned(),
        });
    }
    Ok(target)
}

/// Find the skill package inside an extracted archive: either `SKILL.md` at
/// the root, or exactly one subdirectory that holds it.
fn locate_skill_package(root: &Path) -> Result<PathBuf, TemplateError> {
    let invalid = |message: String| TemplateError::Invalid {
        path: root.display().to_string(),
        message,
    };
    if root.join(qcode_tools::skills::SKILL_FILE).is_file() {
        return Ok(root.to_path_buf());
    }
    let subdirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect()
        })
        .unwrap_or_default();
    if subdirs.len() == 1 && subdirs[0].join(qcode_tools::skills::SKILL_FILE).is_file() {
        return Ok(subdirs[0].clone());
    }
    Err(invalid(qcode_i18n::trp(
        "kernel.err.template.no_skill_in_archive",
        &[qcode_tools::skills::SKILL_FILE],
    )))
}

/// Delete one **imported** template (TEMPLATES.md §8): a skill package removes
/// its directory under `skills/imported/`, every other kind removes its file
/// under `templates/<kind>/<id>.toml`. Built-in templates are embedded in the
/// binary and cannot be deleted — that is the caller's job to enforce.
pub fn delete_imported_template(
    kind: Kind,
    id: &str,
    data_dir: &Path,
) -> Result<(), TemplateError> {
    let target = if kind == Kind::Skill {
        data_dir.join("skills").join("imported").join(id)
    } else {
        imported_dir(data_dir)
            .join(kind.as_str())
            .join(format!("{id}.toml"))
    };
    if !target.exists() {
        return Err(TemplateError::NotFound {
            name: format!("{}/{id}", kind.as_str()),
        });
    }
    let meta = std::fs::symlink_metadata(&target).map_err(|error| TemplateError::WriteFile {
        path: target.clone(),
        error,
    })?;
    if meta.is_dir() {
        std::fs::remove_dir_all(&target).map_err(|error| TemplateError::WriteFile {
            path: target.clone(),
            error,
        })?;
    } else {
        std::fs::remove_file(&target).map_err(|error| TemplateError::WriteFile {
            path: target.clone(),
            error,
        })?;
    }
    tracing::info!(kind = kind.as_str(), id = %id, "deleted imported template");
    Ok(())
}

/// The imported skill directories under `<data_dir>/skills/imported/`.
pub fn imported_skill_names(data_dir: &Path) -> Vec<String> {
    let dir = data_dir.join("skills").join("imported");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// Recursively copy a directory tree. Used by [`import_skill_dir`]; only files
/// and directories are followed (symlinks are left to the skill loader's own
/// checks at discovery time).
fn copy_dir(src: &Path, dest: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dest.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            std::fs::create_dir_all(&target)?;
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

/// The `name:` field of a `SKILL.md` frontmatter, trimmed. A loose parse on
/// purpose: the skill loader is the authority on frontmatter validity, this
/// only needs the name for the import directory.
fn skill_name_from_frontmatter(text: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next().map(str::trim_end) != Some("---") {
        return None;
    }
    for line in lines {
        if line.trim_end() == "---" {
            break;
        }
        if let Some(rest) = line.trim_start().strip_prefix("name:") {
            let value = rest.trim().trim_matches(['"', '\'']);
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    None
}

/// Reject templates that carry a plaintext secret under the exact keys the
/// system treats as "value, not reference": `api_key` and `client_secret`.
/// Environment-variable references (`*_env`, `$NAME` inside `env`) are fine.
fn reject_plaintext_secrets(config: &toml::Table) -> Result<(), TemplateError> {
    fn scan(table: &toml::Table, path: &str, out: &mut Vec<String>) {
        for (key, value) in table {
            let at = if path.is_empty() {
                key.clone()
            } else {
                format!("{path}.{key}")
            };
            match value {
                toml::Value::Table(sub) => scan(sub, &at, out),
                toml::Value::String(text)
                    if matches!(key.as_str(), "api_key" | "client_secret") && !text.is_empty() =>
                {
                    out.push(at);
                }
                _ => {}
            }
        }
    }
    let mut leaks = Vec::new();
    scan(config, "", &mut leaks);
    if leaks.is_empty() {
        return Ok(());
    }
    Err(TemplateError::Invalid {
        path: "template".to_string(),
        message: qcode_i18n::trp("kernel.err.template.plaintext_secret", &[leaks.join(", ")]),
    })
}

/// Every template the user can reach: built-in first, then imported (an
/// imported template with the same id shadows the built-in — R3).
pub fn all_available(data_dir: &Path) -> Vec<Template> {
    let mut templates = all().unwrap_or_default();
    for kind in [Kind::Llm, Kind::Mcp, Kind::Security] {
        templates.extend(imported_templates(kind, data_dir));
    }
    // Built-in skill packages are directories, so they are appended separately
    // from `all()` (which only holds TOML documents).
    templates.extend(
        builtin_skill_names()
            .iter()
            .map(|name| skill_template(name)),
    );
    templates
        .sort_by(|a, b| (a.kind.as_str(), a.id.as_str()).cmp(&(b.kind.as_str(), b.id.as_str())));
    templates
}

/// Look a template up by kind and id: imported first, then built-in (R3).
pub fn find_available(kind: Kind, id: &str, data_dir: &Path) -> Result<Template, TemplateError> {
    if let Some(template) = imported_templates(kind, data_dir)
        .into_iter()
        .find(|template| template.id == id)
    {
        return Ok(template);
    }
    find(kind, id)
}

/// Merge imported provider templates into a loaded config, with the user's own
/// `config.toml` winning over them (TEMPLATES.md §7: `config > imported >
/// catalog`). Called after a config loads; invalid imports are skipped with a
/// warning, so a broken template never breaks startup.
pub fn merge_imported_providers(config: &mut Config, data_dir: &Path) {
    let mut imported = std::collections::BTreeMap::new();
    for template in imported_templates(Kind::Llm, data_dir) {
        match template.config() {
            Ok(parsed) => imported.extend(parsed.providers),
            Err(error) => tracing::warn!(
                template = %template.source,
                %error,
                "skipping imported provider template"
            ),
        }
    }
    if imported.is_empty() {
        return;
    }
    let user = std::mem::take(&mut config.providers);
    let mut merged = imported;
    merged.extend(user);
    config.providers = merged;
}

/// Serialize one provider route as a self-contained (TEMPLATES.md §8.2) template
/// document: fields from the user config if present, else the catalog/package
/// tables. Never writes a key value — only its environment-variable name.
pub fn export_provider(route: &str, config: Option<&Config>) -> Result<String, TemplateError> {
    use crate::config::{Protocol, catalog_entry, package_entry};
    let invalid = |message: String| TemplateError::Invalid {
        path: route.to_string(),
        message,
    };
    let entry = config.and_then(|c| c.providers.get(route));
    let catalog = catalog_entry(route);
    let package = package_entry(route);

    let base_url = entry
        .and_then(|e| e.base_url.clone())
        .or_else(|| catalog.map(|c| c.base_url.to_string()))
        .or_else(|| package.map(|(_, p)| p.base_url.to_string()))
        .unwrap_or_default();
    let api_key_env = entry
        .and_then(|e| e.api_key_env.clone())
        .or_else(|| catalog.map(|c| c.api_key_env.to_string()))
        .or_else(|| package.map(|(_, p)| p.api_key_env.to_string()))
        .unwrap_or_default();
    let api_key_command = entry.and_then(|e| e.api_key_command.clone());
    let protocol = entry
        .and_then(|e| e.protocol)
        .or_else(|| catalog.map(|c| c.protocol))
        .unwrap_or(Protocol::OpenAi);
    let default_model = entry
        .and_then(|e| e.default_model.clone())
        .or_else(|| catalog.and_then(|c| c.default_model.map(str::to_string)))
        .or_else(|| package.and_then(|(_, p)| p.default_model.map(str::to_string)));
    let title = crate::config::provider_display_label(route);

    if base_url.is_empty() {
        return Err(invalid(qcode_i18n::trp(
            "kernel.err.template.no_route",
            &[route.to_string()],
        )));
    }

    let mut provider = toml::Table::new();
    provider.insert("base_url".to_string(), toml::Value::String(base_url));
    if !api_key_env.is_empty() {
        provider.insert(
            "api_key_env".to_string(),
            toml::Value::String(api_key_env.clone()),
        );
    } else if let Some(argv) = api_key_command {
        provider.insert(
            "api_key_command".to_string(),
            toml::Value::Array(
                argv.iter()
                    .map(|arg| toml::Value::String(arg.clone()))
                    .collect(),
            ),
        );
    }
    if protocol != Protocol::OpenAi {
        provider.insert(
            "protocol".to_string(),
            toml::Value::String(protocol.as_str().to_string()),
        );
    }
    if let Some(model) = default_model {
        provider.insert("default_model".to_string(), toml::Value::String(model));
    }
    let mut providers = toml::Table::new();
    providers.insert(route.to_string(), toml::Value::Table(provider));
    let mut config_table = toml::Table::new();
    config_table.insert("providers".to_string(), toml::Value::Table(providers));
    let mut config_root = toml::Table::new();
    config_root.insert("config".to_string(), toml::Value::Table(config_table));
    let body = toml::to_string_pretty(&toml::Value::Table(config_root)).map_err(|error| {
        invalid(qcode_i18n::trp(
            "kernel.err.template.export_render",
            &[error.to_string()],
        ))
    })?;

    let mut out = String::new();
    out.push_str(&format!(
        "# {title} —— 导出模板（TEMPLATES.md §8.2）。\n\
         #\n\
         # 自包含模板：字段完整，可在任意机器上用 `qc config init --template {route}`\n\
         # 或 `qc template import` 使用。密钥只写环境变量名，不写值。\n\n"
    ));
    out.push_str("[template]\n");
    out.push_str(&format!(
        "kind = \"llm\"\n\
         id = \"{route}\"\n\
         title = \"{title}\"\n\
         summary = \"导出自 qcode 内置目录/配置。\"\n\n"
    ));
    if !api_key_env.is_empty() {
        out.push_str(&format!(
            "[[prompt]]\n\
             key = \"api_key\"\n\
             label = \"{api_key_env}\"\n\
             kind = \"secret\"\n\
             env = \"{api_key_env}\"\n\n"
        ));
    }
    out.push_str(&body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-0104 §9: every shipped template parses **and** survives the same
    /// checks a hand-written config file goes through.
    ///
    /// This is the only thing standing between a template and the user: it does
    /// not participate in compilation, so a renamed field or a misspelled key
    /// breaks nothing at build time and would ship as "your new config does not
    /// load". One test over the whole directory is cheaper than discovering that
    /// per platform.
    #[test]
    fn every_template_parses_and_validates() {
        let templates = all().expect("templates must parse");
        assert!(
            !templates.is_empty(),
            "no templates embedded; is `template/` next to this module?"
        );
        for template in &templates {
            template
                .config()
                .unwrap_or_else(|error| panic!("{}: {error}", template.source));
            template
                .document()
                .unwrap_or_else(|error| panic!("{}: {error}", template.source));
        }
    }

    /// The five security backends, and nothing else. A template disappearing is
    /// a user-visible regression, so the list is pinned rather than counted.
    #[test]
    fn the_security_templates_cover_every_backend() {
        let templates = all().unwrap();
        let security: Vec<&str> = templates
            .iter()
            .filter(|template| template.kind == Kind::Security)
            .map(|template| template.id.as_str())
            .collect();
        assert_eq!(
            security,
            vec!["bwrap", "darwin", "landlock", "none", "windows-acl"],
        );
    }

    /// ADR-0104 §7's matrix: each security template pins its own backend, and
    /// `strict` appears exactly once — the macOS one.
    ///
    /// The pairing is the point. `network = "strict"` requires `sandbox-exec`
    /// (`sandbox/mod.rs`: every other backend returns `Unsupported` for
    /// `ProxyOnly`), so a template that picked strict with another backend would
    /// produce a config that loads fine and then fails to assemble.
    #[test]
    fn strict_network_only_ships_with_the_macos_backend() {
        use qcode_tools::sandbox::SandboxMode;
        let mut strict = Vec::new();
        for template in all().unwrap() {
            if template.kind != Kind::Security {
                continue;
            }
            let config = template.config().unwrap();
            let expected = match template.id.as_str() {
                "bwrap" => SandboxMode::Bwrap,
                "darwin" => SandboxMode::SandboxExec,
                "landlock" => SandboxMode::Landlock,
                "none" => SandboxMode::None,
                "windows-acl" => SandboxMode::WindowsAcl,
                other => panic!("unexpected security template {other}"),
            };
            assert_eq!(
                config.sandbox.mode, expected,
                "{} must pin its own backend",
                template.id
            );
            if config.network_plan().strict {
                strict.push((template.id.clone(), config.sandbox.mode));
            }
        }
        assert_eq!(
            strict,
            Vec::<(String, SandboxMode)>::new(),
            "no template may default to strict: it is the one mode that needs \
             Seatbelt, and a default that fails to assemble on Linux/Windows is worse than \
             a comment showing how to enable it",
        );
    }

    /// Shipped extra roots must be **portable**: only `~`-relative spellings,
    /// never an absolute path from somebody's machine.
    ///
    /// The rule changed from "no values at all" to this one: the default config
    /// is supposed to grant read access to the home directory and write access to
    /// Documents on every platform, and a comment cannot do that. What must still
    /// never ship is `/home/q/cot/lib` — that works for exactly one person, and a
    /// wrong read root reads as "a command mysteriously fails", which blames
    /// qcode rather than the template. A missing `~`-relative directory is
    /// skipped with a warning instead of failing (see `check_extra_write`).
    #[test]
    fn shipped_extra_roots_are_home_relative_only() {
        for template in all().unwrap() {
            let config = template.config().unwrap();
            for (list, paths) in [
                ("extra_read", &config.sandbox.extra_read),
                ("extra_writable", &config.sandbox.extra_writable),
            ] {
                for path in paths {
                    let text = path.to_string_lossy();
                    assert!(
                        text == "~" || text.starts_with("~/"),
                        "{}: {list} holds {text:?}; ship `~` or `~/sub/dir` only \
                         (absolute paths are specific to one machine)",
                        template.source,
                    );
                }
            }
        }
    }

    /// `security/none.toml` has no backend, so listing extra roots there would be
    /// a promise nothing keeps.
    #[test]
    fn the_no_sandbox_template_grants_nothing() {
        let config = find(Kind::Security, "none").unwrap().config().unwrap();
        assert!(config.sandbox.extra_read.is_empty());
        assert!(config.sandbox.extra_writable.is_empty());
    }

    /// Every backend template hands over the two roots the default config is
    /// meant to give: read the home, write Documents. Windows is the exception
    /// with a stated reason (its backend does not restrict reads), and it still
    /// carries the lines so the file has one shape everywhere.
    #[test]
    fn every_backend_template_grants_home_read_and_documents_write() {
        for id in ["bwrap", "darwin", "landlock", "windows-acl"] {
            let config = find(Kind::Security, id).unwrap().config().unwrap();
            let read: Vec<String> = config
                .sandbox
                .extra_read
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            let write: Vec<String> = config
                .sandbox
                .extra_writable
                .iter()
                .map(|path| path.display().to_string())
                .collect();
            assert_eq!(read, vec![String::from("~")], "{id}");
            assert_eq!(write, vec![String::from("~/Documents")], "{id}");
        }
    }

    /// Kind and id come from the path, and a disagreeing `[template]` block is
    /// refused: `template list` shows the path, so a file listed as one name and
    /// written as another is a trap.
    #[test]
    fn a_template_block_that_contradicts_its_path_is_refused() {
        let text = r#"
[template]
title = "t"
summary = "s"
kind = "llm"
"#;
        let error = Template::parse("security/landlock.toml", text).unwrap_err();
        assert!(
            format!("{error}").contains("kind"),
            "error should name the kind mismatch: {error}"
        );

        let text = r#"
[template]
title = "t"
summary = "s"
id = "bwrap"
"#;
        let error = Template::parse("security/landlock.toml", text).unwrap_err();
        assert!(
            format!("{error}").contains("named"),
            "error should name the id mismatch: {error}"
        );
    }

    /// A typo in a template's `[config]` must fail loudly. serde drops unknown
    /// keys silently, so without this the template would "work" while ignoring
    /// exactly the line the author meant to set.
    #[test]
    fn a_misspelled_config_key_is_an_error() {
        let text = r#"
[template]
title = "t"
summary = "s"

[config.sandbox]
mode = "landlock"
extra_reed = ["~/x"]
"#;
        let template = Template::parse("security/landlock.toml", text).unwrap();
        let error = template.config().unwrap_err();
        assert!(
            format!("{error}").contains("extra_reed"),
            "error should name the unknown key: {error}"
        );
    }

    /// The `[template]` and `[[prompt]]` sections describe the scaffolding and
    /// must not leak into the generated config file.
    #[test]
    fn the_written_document_carries_only_the_config_section() {
        let text = r#"
[template]
title = "T"
summary = "S"

[[prompt]]
key = "api_key"
label = "KEY"
kind = "secret"
env = "SOME_KEY"

[config.providers.somewhere]
base_url = "https://example.com/v1"
"#;
        let template = Template::parse("llm/somewhere.toml", text).unwrap();
        let document = template.document().unwrap();
        assert!(document.contains("base_url"), "{document}");
        assert!(!document.contains("[template]"), "{document}");
        assert!(!document.contains("prompt"), "{document}");
        assert!(!document.contains('S'), "summary leaked: {document}");
    }

    /// The caveats must survive into the file the user actually gets. This is
    /// the reason [`Template::document`] renders from the source text instead of
    /// from the parsed table: `toml::Table` has no comments, so the "landlock
    /// does not restrict the network" line would silently disappear.
    #[test]
    fn the_written_document_keeps_its_comments() {
        let landlock = find(Kind::Security, "landlock").unwrap();
        let document = landlock.document().unwrap();
        assert!(
            document.contains('#'),
            "generated config has no comments at all:\n{document}"
        );
        assert!(
            document.contains("不限制网络"),
            "the landlock caveat did not survive:\n{document}"
        );
        // And the prefix stripping really happened: a real config has no
        // `[config…]` header.
        assert!(
            !document.contains("[config"),
            "the `config` level was not stripped:\n{document}"
        );
    }

    /// `config_region` cuts from the first config header to EOF, so a template
    /// that put a `[template]`/`[[prompt]]` header *after* its config body would
    /// leak those into the generated file. No shipped template does; this keeps
    /// it that way.
    #[test]
    fn no_template_puts_metadata_after_its_config_body() {
        for template in all().unwrap() {
            let region = config_region(&template.config_text)
                .unwrap_or_else(|| panic!("{}: no [config] section", template.source));
            for line in region.lines() {
                let trimmed = line.trim();
                assert!(
                    !trimmed.starts_with("[template]") && !trimmed.starts_with("[[prompt]]"),
                    "{}: {trimmed} comes after the config body and would leak into the \
                     generated file",
                    template.source,
                );
            }
        }
    }

    /// Each backend template declares the platform it belongs to, because the
    /// backends are platform-specific by construction: `bwrap` has no build
    /// outside Linux, and writing it on macOS produces a file that loads and then
    /// fails to assemble. `none` is the one that applies everywhere.
    #[test]
    fn each_security_template_declares_its_platform() {
        let expected: &[(&str, &[&str])] = &[
            ("bwrap", &["linux"]),
            ("darwin", &["macos"]),
            ("landlock", &["linux"]),
            ("windows-acl", &["windows"]),
            ("none", &[]),
        ];
        for (id, os) in expected {
            let template = find(Kind::Security, id).unwrap();
            assert_eq!(template.os, *os, "{id}");
        }
    }

    /// The platform check itself. A template with no `os` applies everywhere; one
    /// with `os` applies only to those platforms — and every backend template must
    /// claim its own platform while disclaiming the other two.
    #[test]
    fn platform_applicability_is_the_declared_list() {
        let none = find(Kind::Security, "none").unwrap();
        for os in ["linux", "macos", "windows"] {
            assert!(none.applies_on(os), "none must apply on {os}");
        }
        let landlock = find(Kind::Security, "landlock").unwrap();
        assert!(landlock.applies_on("linux"));
        assert!(!landlock.applies_on("macos"));
        assert!(!landlock.applies_on("windows"));
        let darwin = find(Kind::Security, "darwin").unwrap();
        assert!(darwin.applies_on("macos"));
        assert!(!darwin.applies_on("linux"));
    }

    /// Platform notes must reach the file only on the platform they name, because
    /// they exist to explain what a key does (or does not do) *there*. Windows'
    /// `extra_read` is a no-op, and saying so on Linux would be noise.
    #[test]
    fn platform_notes_only_appear_on_their_platform() {
        let windows_acl = find(Kind::Security, "windows-acl").unwrap();
        let on_windows = windows_acl.document_for("windows").unwrap();
        assert!(
            on_windows.contains("extra_read 是空操作"),
            "the Windows-only caveat is missing on Windows:\n{on_windows}"
        );
        let on_linux = windows_acl.document_for("linux").unwrap();
        assert!(
            !on_linux.contains("extra_read 是空操作"),
            "a Windows-only note leaked onto Linux:\n{on_linux}"
        );
        // An unconditional note appears everywhere.
        let none = find(Kind::Security, "none").unwrap();
        for os in ["linux", "macos", "windows"] {
            assert!(
                none.document_for(os).unwrap().contains("不限制任何东西"),
                "the unconditional note is missing on {os}"
            );
        }
    }

    /// Every security template must say what its backend cannot do. The failure
    /// mode this prevents is a user reading "sandbox" and assuming confinement
    /// covers network and reads too.
    #[test]
    fn every_security_template_states_its_limit() {
        // Words that carry the caveat. At least one must appear in each summary,
        // because "已加固" without a stated limit is the thing ADR-0104 §7 bans.
        const LIMIT_WORDS: &[&str] = &[
            "仅",
            "只",
            "不限制",
            "不受",
            "做不到",
            "无法",
            "唯一",
            "全部",
        ];
        for template in all().unwrap() {
            if template.kind != Kind::Security {
                continue;
            }
            assert!(
                LIMIT_WORDS
                    .iter()
                    .any(|word| template.summary.contains(word)),
                "{} must state its limit in `summary`, not just claim safety: {}",
                template.id,
                template.summary,
            );
        }
    }

    /// Every `CATALOG` and `PACKAGES` route has a physical `llm/` template, and
    /// no llm template names a route that does not exist (TEMPLATES.md §6).
    ///
    /// Pinned as *coverage* rather than a fixed list on purpose: adding a
    /// provider to the catalog/package table must not silently leave it without
    /// a one-shot `qc config init --template <route>` scaffold. The only
    /// non-route template allowed is the self-contained `_oauth2-example`.
    #[test]
    fn the_llm_templates_cover_every_catalog_and_package_route() {
        use crate::config::{catalog_entries, package_routes};
        let templates = all().unwrap();
        let llm: Vec<&str> = templates
            .iter()
            .filter(|template| template.kind == Kind::Llm)
            .map(|template| template.id.as_str())
            .collect();
        for entry in catalog_entries() {
            assert!(
                llm.contains(&entry.route),
                "no llm template for catalog route {}",
                entry.route
            );
        }
        for route in package_routes() {
            assert!(
                llm.contains(&route),
                "no llm template for package route {route}"
            );
        }
        for id in &llm {
            if *id == "_oauth2-example" {
                continue;
            }
            assert!(
                crate::config::catalog_entry(id).is_some()
                    || crate::config::package_entry(id).is_some(),
                "llm template {id} names a route that is neither catalog nor package"
            );
        }
    }

    /// Import → store → merge into a config (TEMPLATES.md §7): the imported
    /// provider shows up under the user config, and the user's own entry still
    /// wins for a route they configured themselves.
    #[test]
    fn import_then_merge_brings_the_provider_in() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("my-gateway.toml");
        std::fs::write(
            &source,
            r#"[template]
kind = "llm"
id = "my-gateway"
title = "My Gateway"
summary = "self-contained"

[config.providers.my-gateway]
base_url = "https://gw.example.com/v1"
api_key_env = "MY_GW_KEY"
protocol = "openai"
"#,
        )
        .expect("write source");
        let imported = import_template(&source, dir.path()).expect("import");
        assert_eq!(imported.kind, Kind::Llm);
        assert_eq!(imported.id, "my-gateway");
        assert!(dir.path().join("templates/llm/my-gateway.toml").exists());

        let mut config = crate::config::Config::default();
        merge_imported_providers(&mut config, dir.path());
        let provider = config.providers.get("my-gateway").expect("merged in");
        assert_eq!(
            provider.base_url.as_deref(),
            Some("https://gw.example.com/v1")
        );
        assert_eq!(provider.api_key_env.as_deref(), Some("MY_GW_KEY"));

        // The user's own entry for the same route wins over the import.
        let mut config = crate::config::Config::default();
        config.providers.insert(
            "my-gateway".to_string(),
            crate::config::ProviderConfig {
                api_key_env: Some("USER_KEY".to_string()),
                ..Default::default()
            },
        );
        merge_imported_providers(&mut config, dir.path());
        assert_eq!(
            config.providers["my-gateway"].api_key_env.as_deref(),
            Some("USER_KEY")
        );
    }

    /// A JSON template imports and normalizes to the same TOML store shape.
    #[test]
    fn json_templates_import_into_toml() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("gateway.json");
        std::fs::write(
            &source,
            r#"{
  "template": { "kind": "llm", "id": "gw", "title": "GW", "summary": "s" },
  "config": {
    "providers": {
      "gw": { "base_url": "https://gw.example.com/v1", "api_key_env": "GW_KEY" }
    }
  }
}"#,
        )
        .expect("write source");
        let imported = import_template(&source, dir.path()).expect("import json");
        assert_eq!(imported.id, "gw");
        let stored = std::fs::read_to_string(dir.path().join("templates/llm/gw.toml"))
            .expect("stored as toml");
        assert!(stored.contains("api_key_env"), "{stored}");
    }

    /// Import refuses a template that would write a plaintext secret.
    #[test]
    fn import_rejects_plaintext_secrets() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("leaky.toml");
        std::fs::write(
            &source,
            r#"[template]
kind = "llm"
id = "leaky"
title = "t"
summary = "s"

[config.providers.leaky]
base_url = "https://example.com/v1"
api_key = "sk-plaintext"
"#,
        )
        .expect("write source");
        let error = import_template(&source, dir.path()).unwrap_err();
        // The message names the leaked field path, which is locale-independent
        // (the i18n text around it differs by locale). The path starts inside
        // the `[config]` content, so it has no `config.` prefix.
        assert!(
            format!("{error}").contains("providers.leaky.api_key"),
            "{error}"
        );
    }

    /// Import refuses a file that does not declare its own kind or id: the
    /// imported file name is the user's choice, not an authority.
    #[test]
    fn import_requires_declared_kind_and_id() {
        let dir = tempfile::tempdir().expect("temp dir");
        for text in [
            r#"[template]
title = "t"
summary = "s"
"#,
            r#"[template]
kind = "llm"
title = "t"
summary = "s"
"#,
        ] {
            let source = dir.path().join("anonymous.toml");
            std::fs::write(&source, text).expect("write source");
            assert!(
                import_template(&source, dir.path()).is_err(),
                "anonymous template must be refused: {text}"
            );
        }
    }

    /// `export_provider` renders a self-contained template that re-imports and
    /// resolves to the same route, and never writes a key value.
    #[test]
    fn export_provider_round_trips() {
        let text = export_provider("xiaomi", None).expect("export");
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("exported.toml");
        std::fs::write(&source, &text).expect("write export");
        let imported = import_template(&source, dir.path()).expect("re-import");
        let config = imported.config().expect("exported config validates");
        let provider = config.providers.get("xiaomi").expect("route declared");
        assert_eq!(
            provider.base_url.as_deref(),
            Some("https://api.xiaomimimo.com/v1")
        );
        assert_eq!(provider.api_key_env.as_deref(), Some("XIAOMI_API_KEY"));
        assert!(
            !text.contains("sk-"),
            "export must never contain a key value:\n{text}"
        );
    }

    /// An exported route that is neither catalog nor package is refused.
    #[test]
    fn export_refuses_unknown_routes() {
        assert!(export_provider("no-such-route", None).is_err());
    }

    /// `find_available` prefers an imported template over the built-in one (R3).
    #[test]
    fn find_available_prefers_imported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let source = dir.path().join("deepseek.toml");
        std::fs::write(
            &source,
            r#"[template]
kind = "llm"
id = "deepseek"
title = "Imported DeepSeek"
summary = "s"

[config.providers.deepseek]
base_url = "https://custom.example.com/v1"
api_key_env = "CUSTOM_DEEPSEEK_KEY"
"#,
        )
        .expect("write source");
        import_template(&source, dir.path()).expect("import");
        let found = find_available(Kind::Llm, "deepseek", dir.path()).expect("found");
        assert_eq!(found.title, "Imported DeepSeek");
        // Without a data dir the built-in one is still reachable.
        let builtin = find(Kind::Llm, "deepseek").expect("builtin");
        assert_eq!(builtin.title, "DeepSeek");
    }

    /// A skill directory imports under its frontmatter `name` (the skill
    /// loader requires directory name == frontmatter name), and a second
    /// import of the same skill is refused.
    #[test]
    fn skill_dir_import_uses_frontmatter_name() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("any-dir-name");
        std::fs::create_dir_all(&src).expect("mkdir");
        std::fs::write(
            src.join("SKILL.md"),
            "---\nname: real-skill\ndescription: d\n---\nbody\n",
        )
        .expect("write SKILL.md");
        let name = import_skill_dir(&src, dir.path()).expect("import");
        assert_eq!(name, "real-skill");
        assert!(
            dir.path()
                .join("skills/imported/real-skill/SKILL.md")
                .exists()
        );
        // Same-name re-import is refused.
        let error = import_skill_dir(&src, dir.path()).unwrap_err();
        assert!(format!("{error}").contains("real-skill"), "{error}");
    }

    /// A directory without SKILL.md is refused as a skill package.
    #[test]
    fn skill_dir_import_requires_skill_md() {
        let dir = tempfile::tempdir().expect("temp dir");
        let src = dir.path().join("not-a-skill");
        std::fs::create_dir_all(&src).expect("mkdir");
        let error = import_skill_dir(&src, dir.path()).unwrap_err();
        assert!(format!("{error}").contains("SKILL.md"), "{error}");
    }

    /// Every built-in skill package exists, is discoverable by name, and can
    /// be materialised into a skills root with its `SKILL.md` intact.
    #[test]
    fn builtin_skill_packages_materialise() {
        let names = builtin_skill_names();
        assert!(
            !names.is_empty(),
            "no skill packages under template/skill/; rust-embed picks up files \
             relative to qcode-kernel, so `template/skill/` must sit beside `llm/`"
        );
        for name in &names {
            let template = find(Kind::Skill, name).expect("skill findable by name");
            assert_eq!(template.id, *name);
            let dir = tempfile::tempdir().expect("temp dir");
            let dest = dir.path().join(name);
            let files = materialize_builtin_skill(name, &dest).expect("materialise");
            assert!(files > 0, "{name}: no files");
            let md = std::fs::read_to_string(dest.join("SKILL.md"))
                .unwrap_or_else(|error| panic!("{name}: {error}"));
            assert!(
                md.starts_with("---"),
                "{name}: SKILL.md must open with frontmatter"
            );
            // The loader requires directory name == frontmatter name.
            assert!(
                md.contains(&format!("name: {name}")),
                "{name}: frontmatter name must match the directory"
            );
        }
    }

    /// A `.zip` skill archive imports under the frontmatter name, exactly like
    /// a directory import.
    #[test]
    fn zip_skill_archive_imports() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pkg.zip");
        let mut writer = zip::write::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("SKILL.md", zip::write::SimpleFileOptions::default())
            .expect("start");
        writer
            .write_all(b"---\nname: zip-skill\ndescription: d\n---\nbody\n")
            .expect("write");
        let bytes = writer.finish().expect("finish zip").into_inner();
        std::fs::write(&archive, bytes).expect("write archive");

        let name = import_skill_archive(&archive, dir.path()).expect("import");
        assert_eq!(name, "zip-skill");
        assert!(
            dir.path()
                .join("skills/imported/zip-skill/SKILL.md")
                .exists()
        );
    }

    /// A `.tar.gz` skill archive imports too, and a single wrapping directory
    /// inside the archive is followed to `SKILL.md`.
    #[test]
    fn tar_gz_skill_archive_imports() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("pkg.tar.gz");
        let body = b"---\nname: tar-skill\ndescription: d\n---\nbody\n";
        let mut tar_buf = Vec::new();
        {
            let mut builder = tar::Builder::new(&mut tar_buf);
            let mut header = tar::Header::new_gnu();
            header.set_path("wrapped/SKILL.md").expect("path");
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append(&header, body.as_slice()).expect("append");
            builder.finish().expect("finish tar");
        }
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&tar_buf).expect("gzip");
        let gz_bytes = encoder.finish().expect("finish gzip");
        std::fs::write(&archive, gz_bytes).expect("write archive");

        let name = import_skill_archive(&archive, dir.path()).expect("import");
        assert_eq!(name, "tar-skill");
        assert!(
            dir.path()
                .join("skills/imported/tar-skill/SKILL.md")
                .exists()
        );
    }

    /// An archive member that escapes the target directory is refused.
    #[test]
    fn skill_archive_rejects_path_traversal() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("evil.zip");
        let mut writer = zip::write::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("../escape.txt", zip::write::SimpleFileOptions::default())
            .expect("start");
        writer.write_all(b"x").expect("write");
        let bytes = writer.finish().expect("finish zip").into_inner();
        std::fs::write(&archive, bytes).expect("write archive");

        let error = import_skill_archive(&archive, dir.path()).unwrap_err();
        assert!(format!("{error}").contains("escape"), "{error}");
    }

    /// An archive without SKILL.md is refused.
    #[test]
    fn skill_archive_requires_skill_md() {
        use std::io::Write as _;
        let dir = tempfile::tempdir().expect("temp dir");
        let archive = dir.path().join("empty.zip");
        let mut writer = zip::write::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer
            .start_file("readme.txt", zip::write::SimpleFileOptions::default())
            .expect("start");
        writer.write_all(b"hello").expect("write");
        let bytes = writer.finish().expect("finish zip").into_inner();
        std::fs::write(&archive, bytes).expect("write archive");

        let error = import_skill_archive(&archive, dir.path()).unwrap_err();
        assert!(format!("{error}").contains("SKILL.md"), "{error}");
    }

    /// llm templates apply everywhere (ADR-0104 §9): unlike the security
    /// backends, none of them is bound to a platform.
    #[test]
    fn llm_templates_apply_on_every_platform() {
        for template in all().unwrap() {
            if template.kind != Kind::Llm {
                continue;
            }
            assert!(
                template.os.is_empty(),
                "{} declares os = {:?}",
                template.id,
                template.os
            );
            for os in ["linux", "macos", "windows"] {
                assert!(
                    template.applies_on(os),
                    "{} must apply on {os}",
                    template.id
                );
            }
        }
    }

    /// Reference templates must not copy catalog fields (ADR-0104 §5): the
    /// catalog is the single fact source, and a `base_url` written into a
    /// template would be the second copy that drifts. The generated document
    /// carries no `base_url`, and the parsed config leaves the route's endpoint
    /// at its catalog default.
    #[test]
    fn reference_templates_do_not_copy_catalog_fields() {
        for template in all().unwrap() {
            if template.kind != Kind::Llm || template.catalog.is_none() {
                continue;
            }
            let document = template.document().unwrap();
            // The word may appear in the caveat text (saying what the catalog
            // supplies); an actual `key = value` line must not.
            assert!(
                !document.contains("base_url ="),
                "{} must not write base_url: {document}",
                template.id,
            );
            assert!(
                !document.contains("default_model ="),
                "{} must not write default_model: {document}",
                template.id,
            );
            let config = template.config().unwrap();
            let provider = config
                .providers
                .get(&template.id)
                .unwrap_or_else(|| panic!("{} must declare its own route", template.id));
            assert!(
                provider.base_url.is_none(),
                "{} sets base_url = {:?}; leave it to the catalog",
                template.id,
                provider.base_url,
            );
        }
    }

    /// `ollama` is the keyless reference template: no prompt, no api_key_env —
    /// a local endpoint has no key to ask for (ADR-0104 §5).
    #[test]
    fn the_ollama_template_is_keyless() {
        let template = find(Kind::Llm, "ollama").unwrap();
        assert!(template.prompts.is_empty(), "ollama must not ask for a key");
        let config = template.config().unwrap();
        let provider = config.providers.get("ollama").unwrap();
        assert!(provider.api_key_env.is_none());
        assert!(provider.api_key_command.is_none());
    }

    /// The oauth2 example is self-contained (ADR-0104 §5/§6): it carries its
    /// own `base_url`, `protocol` and `api_key_command`, and never an
    /// `api_key_env`. It also demonstrates the prompt machinery: `${project}`
    /// is substituted from a text answer.
    #[test]
    fn the_oauth2_example_is_self_contained() {
        let template = find(Kind::Llm, "_oauth2-example").unwrap();
        assert!(template.catalog.is_none(), "self-contained template");
        let document = template.document().unwrap();
        for needle in ["base_url", "api_key_command", "protocol", "${project}"] {
            assert!(document.contains(needle), "{needle} missing:\n{document}");
        }
        assert!(
            !document.contains("api_key_env"),
            "self-contained template must not use api_key_env:\n{document}"
        );
        let answers = HashMap::from([("project".to_string(), "my-gcp".to_string())]);
        let out = template.substitute(&answers).unwrap();
        assert!(out.contains("my-gcp"), "{out}");
        assert!(!out.contains("${project}"), "{out}");
    }

    /// Secret answers never land in the generated file (ADR-0104 §4): the file
    /// carries only the environment variable name. Even if a caller hands over
    /// a secret answer, substituting it is refused — the prompt kind makes it
    /// invisible.
    #[test]
    fn secret_answers_never_land_in_the_file() {
        let template = find(Kind::Llm, "deepseek").unwrap();
        let answers = HashMap::from([("api_key".to_string(), "sk-secret-value".to_string())]);
        let out = template.substitute(&answers).unwrap();
        assert!(
            !out.contains("sk-secret-value"),
            "a secret answer leaked into the config:\n{out}"
        );
        assert!(out.contains("DEEPSEEK_API_KEY"), "{out}");
    }

    /// A text/path prompt without an answer is an error, not an empty line: the
    /// generated file would silently miss the field the template promised.
    #[test]
    fn substitution_requires_prompt_answers() {
        let template = find(Kind::Llm, "_oauth2-example").unwrap();
        let error = template.substitute(&HashMap::new()).unwrap_err();
        assert!(
            format!("{error}").contains("project"),
            "error should name the unanswered prompt: {error}"
        );
    }

    /// A `${…}` nobody can answer is a template defect. The same check that
    /// keeps secret values out of the file also catches a template that forgot
    /// to declare its own placeholder.
    #[test]
    fn unresolved_placeholder_is_an_error() {
        let text = r#"
[template]
kind = "llm"
title = "T"
summary = "S"

[config.providers.ghost]
base_url = "https://example.com/${nobody}"
"#;
        let template = Template::parse("llm/ghost.toml", text).unwrap();
        let error = template.substitute(&HashMap::new()).unwrap_err();
        assert!(
            format!("{error}").contains("nobody"),
            "error should name the unresolved placeholder: {error}"
        );
    }

    /// A reference template naming a route the catalog does not ship has
    /// nothing to fall back to; `config()` must refuse it at the template layer
    /// rather than write a config whose "rest comes from the catalog" is a lie.
    #[test]
    fn a_catalog_reference_must_name_a_builtin_route() {
        let text = r#"
[template]
kind = "llm"
title = "T"
summary = "S"
catalog = "not-a-route"

[config.providers.ghost]
api_key_env = "GHOST_KEY"
"#;
        let template = Template::parse("llm/ghost.toml", text).unwrap();
        let error = template.config().unwrap_err();
        assert!(
            format!("{error}").contains("not-a-route"),
            "error should name the missing route: {error}"
        );
    }

    /// Path answers have `~` expanded before substitution, so a template can
    /// write a home-relative value without knowing the home. The expected
    /// expansion is computed with the same helper the implementation uses,
    /// keeping the test home-independent.
    #[test]
    fn path_answers_expand_tilde() {
        let text = r#"
[template]
kind = "llm"
title = "T"
summary = "S"

[[prompt]]
key = "dir"
label = "dir"
kind = "path"

[config.providers.local]
base_url = "http://localhost"
extra_body = { dir = "${dir}" }
"#;
        let template = Template::parse("llm/local.toml", text).unwrap();
        let home = crate::config::home_dir();
        let expected = crate::config::expand_tilde(Path::new("~/lib"), home.as_deref());
        let answers = HashMap::from([("dir".to_string(), "~/lib".to_string())]);
        let out = template.substitute(&answers).unwrap();
        assert!(
            out.contains(&expected.to_string_lossy().into_owned()),
            "{out}"
        );
        assert!(!out.contains("~/lib"), "the raw answer leaked:\n{out}");
    }

    /// Imported templates and skill packages can be deleted; a second delete
    /// of the same id is refused, and a built-in template is never found in
    /// the import directory.
    #[test]
    fn delete_imported_template_removes_the_file_or_dir() {
        let dir = tempfile::tempdir().expect("temp dir");
        // A provider template.
        let source = dir.path().join("gw.toml");
        std::fs::write(
            &source,
            r#"[template]
kind = "llm"
id = "del-gw"
title = "t"
summary = "s"

[config.providers.del-gw]
base_url = "https://gw.example.com/v1"
api_key_env = "GW_KEY"
"#,
        )
        .expect("write");
        import_template(&source, dir.path()).expect("import");
        let file = dir.path().join("templates/llm/del-gw.toml");
        assert!(file.exists());
        delete_imported_template(Kind::Llm, "del-gw", dir.path()).expect("delete");
        assert!(!file.exists());
        assert!(delete_imported_template(Kind::Llm, "del-gw", dir.path()).is_err());

        // A skill package directory.
        let skill = dir.path().join("pkg");
        std::fs::create_dir_all(&skill).expect("mkdir");
        std::fs::write(
            skill.join("SKILL.md"),
            "---\nname: del-skill\ndescription: d\n---\nbody\n",
        )
        .expect("write");
        import_skill_dir(&skill, dir.path()).expect("import skill");
        let skill_dir = dir.path().join("skills/imported/del-skill");
        assert!(skill_dir.exists());
        delete_imported_template(Kind::Skill, "del-skill", dir.path()).expect("delete skill");
        assert!(!skill_dir.exists());
    }

    /// `imported_skill_names` lists exactly the imported skill directories.
    #[test]
    fn imported_skill_names_lists_imported_dirs() {
        let dir = tempfile::tempdir().expect("temp dir");
        assert!(imported_skill_names(dir.path()).is_empty());
        for name in ["a-skill", "b-skill"] {
            let skill = dir.path().join(name);
            std::fs::create_dir_all(&skill).expect("mkdir");
            std::fs::write(
                skill.join("SKILL.md"),
                format!("---\nname: {name}\ndescription: d\n---\n"),
            )
            .expect("write");
            import_skill_dir(&skill, dir.path()).expect("import");
        }
        let names = imported_skill_names(dir.path());
        assert_eq!(names, vec!["a-skill".to_string(), "b-skill".to_string()]);
    }
}
