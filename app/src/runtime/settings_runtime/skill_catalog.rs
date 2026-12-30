//! Metadata displayed by the User Skills settings page. Only scan the profile's immediate skill folders.
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static HEADER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?s)^---\r?\n(.*?)\r?\n---(?:\r?\n)?").unwrap());
const FILE_LIMIT: u64 = 24 * 1024;
const README: &str = r#"Netcatty user skills

Add one folder per skill inside this directory.
Each skill folder must contain a SKILL.md file.

Example layout:
  Skills/
    My Skill/
      SKILL.md

Minimal SKILL.md:
  ---
  name: My Skill
  description: Short summary of what this skill helps with.
  ---

  Write the skill instructions here.

After adding or editing a skill, reopen the AI settings page or start a new chat to refresh the list.
"#;

use netcatty_catty_core::user_skills::{self, slug, Skill};
pub(crate) struct Catalog {
    pub path: PathBuf,
    pub skills: Vec<Skill>,
}
impl Catalog {
    pub fn reserved(&self) -> HashSet<String> {
        self.skills
            .iter()
            .filter(|s| s.warnings.is_empty())
            .map(|s| s.slug.clone())
            .collect()
    }
}
fn strip_quotes(value: &str) -> &str {
    ['"', char::from(39)]
        .into_iter()
        .find_map(|q| value.strip_prefix(q)?.strip_suffix(q))
        .unwrap_or(value)
        .trim()
}
fn read_header(file: &Path, skill: &mut Skill) -> io::Result<()> {
    let meta = match file.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            skill.warnings.push("Missing SKILL.md".into());
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if meta.is_symlink() {
        skill
            .warnings
            .push("SKILL.md must not be a symbolic link.".into());
        return Ok(());
    }
    if !meta.is_file() {
        skill
            .warnings
            .push("SKILL.md must be a regular file.".into());
        return Ok(());
    }
    let too_large = |size| format!("SKILL.md is too large ({size} bytes > {FILE_LIMIT} bytes).");
    if meta.len() > FILE_LIMIT {
        skill.warnings.push(too_large(meta.len()));
        return Ok(());
    }
    let mut bytes = Vec::new();
    fs::File::open(file)?
        .take(FILE_LIMIT + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > FILE_LIMIT {
        skill.warnings.push(too_large(bytes.len() as u64));
        return Ok(());
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut name = "";
    let mut description = "";
    if let Some(caps) = HEADER.captures(&text) {
        if let Some(header) = caps.get(1) {
            for line in header.as_str().lines() {
                let Some((key, value)) = line.trim().split_once(':') else {
                    continue;
                };
                let value = strip_quotes(strip_quotes(value.trim()));
                match key.trim() {
                    "name" => name = value,
                    "description" => description = value,
                    _ => {}
                }
            }
        }
        if let Some(full) = caps.get(0) {
            skill.body = text[full.end()..].trim().to_owned();
        }
    } else {
        skill.warnings.push("Missing YAML frontmatter.".into());
    }
    if name.is_empty() {
        skill
            .warnings
            .push("Missing frontmatter field: name.".into());
    } else {
        skill.name = name.to_owned();
        skill.slug = slug(name);
    }
    skill.description = description.to_owned();
    let len = description.encode_utf16().count();
    if len == 0 {
        skill
            .warnings
            .push("Missing frontmatter field: description.".into());
    } else if len > 500 {
        skill
            .warnings
            .push(format!("Description is too long ({len} chars > 500)."));
    }
    if skill.slug.is_empty() {
        skill.warnings.push(
            "Skill name must include ASCII letters or digits to generate a usable slug.".into(),
        );
    }
    Ok(())
}

pub(crate) fn scan(profile: &Path) -> io::Result<Catalog> {
    let path = profile.join("Skills");
    fs::create_dir_all(&path)?;
    if !path.symlink_metadata()?.is_dir() {
        return Err(io::Error::other(
            "Skills must be a directory inside the profile.",
        ));
    }
    let mut entries = fs::read_dir(&path)?.collect::<io::Result<Vec<_>>>()?;
    if entries.is_empty() {
        match fs::File::create_new(path.join("README.txt")) {
            Ok(mut file) => file.write_all(README.as_bytes())?,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    entries.sort_by_key(|d| d.file_name());
    let mut skills = Vec::new();
    let mut counts = HashMap::<String, usize>::new();
    for dir in entries {
        let name = dir.file_name().to_string_lossy().into_owned();
        if !dir.file_type()?.is_dir() || name.contains('\\') {
            continue;
        }
        let mut skill = Skill {
            slug: slug(&name),
            name: name.clone(),
            directory: name,
            description: String::new(),
            body: String::new(),
            warnings: vec![],
        };
        if let Err(e) = read_header(&dir.path().join("SKILL.md"), &mut skill) {
            skill
                .warnings
                .push(format!("Failed to read SKILL.md ({e})."));
        }
        if skill.warnings.is_empty() {
            *counts.entry(skill.slug.clone()).or_default() += 1;
        }
        skills.push(skill);
    }
    for skill in &mut skills {
        if skill.warnings.is_empty() && counts.get(&skill.slug).is_some_and(|n| *n > 1) {
            skill.warnings.push(format!(
                "Duplicate skill slug \"{}\". Rename the skill or change its frontmatter name.",
                skill.slug
            ));
        }
    }
    Ok(Catalog { path, skills })
}
pub(crate) fn reserved(profile: &Path) -> HashSet<String> {
    scan(profile).map(|c| c.reserved()).unwrap_or_default()
}

pub(crate) fn build_user_skills_context(
    profile: &Path,
    prompt: &str,
    selected_slugs: &[String],
) -> Option<String> {
    scan(profile)
        .ok()
        .and_then(|catalog| user_skills::context(&catalog.skills, prompt, selected_slugs))
        .or_else(|| user_skills::explicit_fallback(selected_slugs))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reserves_only_unique_ready_skills_from_the_profile() {
        let root = tempfile::tempdir().unwrap();
        let skills = root.path().join("Skills");
        for (dir, name, desc) in [
            ("real", "Help docs", "Explanation"),
            ("one", "Dupe", "Valid"),
            ("two", "Dupe", "Valid"),
            ("bad", "Hidden", ""),
        ] {
            let child = skills.join(dir);
            std::fs::create_dir_all(&child).unwrap();
            std::fs::write(
                child.join("SKILL.md"),
                format!("---\r\nname: '{name}'\r\ndescription: {desc}\r\n---\r\nBody"),
            )
            .unwrap();
        }
        #[cfg(unix)]
        {
            let link = skills.join("link");
            std::fs::create_dir(&link).unwrap();
            std::os::unix::fs::symlink(skills.join("real/SKILL.md"), link.join("SKILL.md"))
                .unwrap();
            std::os::unix::fs::symlink(skills.join("real"), skills.join("dir-link")).unwrap();
        }
        assert_eq!(reserved(root.path()), HashSet::from(["help-docs".into()]));
    }
    #[test]
    fn validates_metadata_per_folder_without_aborting_the_catalog() {
        let root = tempfile::tempdir().unwrap();
        let empty = scan(root.path()).unwrap();
        assert!(empty.skills.is_empty());
        let path = &empty.path;
        let definitions = [
            ("plain", "Not a skill".to_string()),
            ("folder", String::new()),
            ("oversize", "x".repeat(FILE_LIMIT as usize + 1)),
            (
                "unicode",
                format!("---\nname: 文本\ndescription: {}\n---", "🐈".repeat(251)),
            ),
            (
                "valid",
                format!(
                    "---\nname: 'Two Words'\ndescription: {}\n---",
                    "🐈".repeat(250)
                ),
            ),
        ];
        for (dir, content) in definitions {
            let folder = path.join(dir);
            fs::create_dir(&folder).unwrap();
            if dir == "folder" {
                fs::create_dir(folder.join("SKILL.md")).unwrap();
            } else {
                fs::write(folder.join("SKILL.md"), content).unwrap();
            }
        }
        let catalog = scan(root.path()).unwrap();
        assert_eq!(catalog.reserved(), HashSet::from(["two-words".to_owned()]));
        let warnings = |dir: &str| {
            catalog
                .skills
                .iter()
                .find(|s| s.directory == dir)
                .unwrap()
                .warnings
                .as_slice()
        };
        assert_eq!(
            warnings("plain"),
            [
                "Missing YAML frontmatter.",
                "Missing frontmatter field: name.",
                "Missing frontmatter field: description."
            ]
        );
        assert_eq!(warnings("folder"), ["SKILL.md must be a regular file."]);
        assert_eq!(
            warnings("oversize"),
            ["SKILL.md is too large (24577 bytes > 24576 bytes)."]
        );
        assert_eq!(
            warnings("unicode"),
            [
                "Description is too long (502 chars > 500).",
                "Skill name must include ASCII letters or digits to generate a usable slug."
            ]
        );
    }
}
