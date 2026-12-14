//! The collections: `collections.toml` in the data directory. A collection has settings of its
//! own, and items, each a script with settings that override the collection's.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{
    resolve_dir, scripts,
    store::{Error, Result, write_atomically},
    taskfile::Header,
};

/// An item of a collection: a script, and how it runs here.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemDef {
    /// The script's path in the scripts folder.
    pub script: String,
    /// Empty: the script's file name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// Empty: the collection's folder. Relative: to it.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    /// Over the collection's variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
}

impl ItemDef {
    /// The name it goes by: its own, or the script's.
    pub fn name(&self) -> &str {
        if self.name.is_empty() { scripts::stem(&self.script) } else { &self.name }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectionDef {
    pub name: String,
    /// Empty: the script's `# dir:`, else the folder ttr was started in. Relative: to that folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub dir: String,
    /// Over the script's `# env:` variables.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The scripts of the `package.json` in its folder that are tasks of it too, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub package: Vec<String>,
    #[serde(default, rename = "item", skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<ItemDef>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collections {
    #[serde(default, rename = "collection")]
    pub collections: Vec<CollectionDef>,
}

impl Collections {
    /// The file's collections; none if there is no file yet.
    pub fn load(path: &Path) -> Result<Self> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| Error::Parse(path.to_owned(), e)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(Error::Io(path.to_owned(), e)),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomically(path, &toml::to_string_pretty(self)?)
    }

    /// Adds what `other` has and this doesn't: new collections, and new items of the same ones.
    pub fn merge(&mut self, other: Collections) {
        for collection in other.collections {
            match self.collections.iter_mut().find(|c| c.name == collection.name) {
                Some(found) => {
                    for item in collection.items {
                        if found.items.iter().all(|i| i.name() != item.name()) {
                            found.items.push(item);
                        }
                    }
                }
                None => self.collections.push(collection),
            }
        }
    }
}

/// Where an item runs and with what variables: the script's header, then the collection, then
/// the item, each over the one before. An empty folder is the one before's, a relative one is
/// against it; `base` is the folder ttr was started in.
pub fn effective(
    header: &Header,
    collection: &CollectionDef,
    item: &ItemDef,
    base: &Path,
) -> (PathBuf, BTreeMap<String, String>) {
    let script = resolve_dir(&header.dir, base);
    let collection_dir =
        if collection.dir.trim().is_empty() { script } else { resolve_dir(&collection.dir, base) };
    let dir = if item.dir.trim().is_empty() {
        collection_dir
    } else {
        resolve_dir(&item.dir, &collection_dir)
    };
    let mut env = header.env.clone();
    env.extend(collection.env.clone());
    env.extend(item.env.clone());
    (dir, env)
}

/// Variables as one line: `A=1; B=two`.
pub fn env_line(env: &BTreeMap<String, String>) -> String {
    env.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
}

/// Variables from a line like `A=1; B=two`.
pub fn parse_env(line: &str) -> std::result::Result<BTreeMap<String, String>, String> {
    let mut env = BTreeMap::new();
    for part in line.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let Some((name, value)) = part.split_once('=') else {
            return Err(format!("{part}: a variable is NAME=value"));
        };
        let name = name.trim();
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(format!("{part}: a variable's name has no spaces"));
        }
        env.insert(name.to_owned(), value.trim().to_owned());
    }
    Ok(env)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn round_trips_and_leaves_out_empty_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.toml");
        let collections = Collections {
            collections: vec![CollectionDef {
                name: "web".into(),
                dir: "~/proj".into(),
                env: env(&[("NODE_ENV", "development")]),
                package: vec!["lint".into()],
                items: vec![
                    ItemDef { script: "web/dev.sh".into(), ..ItemDef::default() },
                    ItemDef {
                        script: "web/dev.sh".into(),
                        name: "dev on 4000".into(),
                        dir: "frontend".into(),
                        env: env(&[("PORT", "4000")]),
                    },
                ],
            }],
        };
        collections.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[[collection.item]]"), "{text}");
        assert_eq!(text.matches("name =").count(), 2, "{text}");
        assert_eq!(Collections::load(&path).unwrap(), collections);
        assert_eq!(collections.collections[0].items[0].name(), "dev");
        assert_eq!(collections.collections[0].items[1].name(), "dev on 4000");
    }

    #[test]
    fn each_level_overrides_the_one_before() {
        let base = Path::new("/start");
        let header = Header {
            dir: "from-script".into(),
            env: env(&[("A", "s"), ("B", "s")]),
            ..Header::default()
        };
        let mut collection =
            CollectionDef { env: env(&[("B", "c"), ("C", "c")]), ..CollectionDef::default() };
        let mut item = ItemDef { env: env(&[("C", "i")]), ..ItemDef::default() };
        let (dir, vars) = effective(&header, &collection, &item, base);
        assert_eq!(dir, base.join("from-script"));
        assert_eq!(vars, env(&[("A", "s"), ("B", "c"), ("C", "i")]));

        collection.dir = "proj".into();
        assert_eq!(effective(&header, &collection, &item, base).0, base.join("proj"));
        item.dir = "web".into();
        assert_eq!(effective(&header, &collection, &item, base).0, base.join("proj/web"));
        let empty = Header::default();
        collection.dir = String::new();
        assert_eq!(effective(&empty, &collection, &item, base).0, base.join("web"));
    }

    #[test]
    fn env_lines() {
        let vars = parse_env(" A=1 ; B = two words;; ").unwrap();
        assert_eq!(vars, env(&[("A", "1"), ("B", "two words")]));
        assert_eq!(env_line(&vars), "A=1; B=two words");
        assert!(parse_env("A").is_err());
        assert!(parse_env("A B=1").is_err());
        assert_eq!(parse_env("").unwrap(), BTreeMap::new());
    }

    #[test]
    fn merges_new_collections_and_items() {
        let item = |script: &str| ItemDef { script: script.into(), ..ItemDef::default() };
        let mut ours = Collections {
            collections: vec![CollectionDef {
                name: "web".into(),
                items: vec![item("a.sh")],
                ..Default::default()
            }],
        };
        ours.merge(Collections {
            collections: vec![
                CollectionDef {
                    name: "web".into(),
                    items: vec![item("x/a.sh"), item("b.sh")],
                    ..Default::default()
                },
                CollectionDef { name: "api".into(), ..Default::default() },
            ],
        });
        assert_eq!(ours.collections.len(), 2);
        let names: Vec<&str> = ours.collections[0].items.iter().map(ItemDef::name).collect();
        assert_eq!(names, ["a", "b"]);
    }
}
