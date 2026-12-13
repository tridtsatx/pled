//! Single-key writes into the user's config files that keep the file as the
//! user wrote it: comments, key order, blank lines and quoting survive, and
//! only the touched value changes. The file is edited as a `toml_edit`
//! document rather than re-serialised from a parsed table.

use std::io::Write;
use std::path::Path;

use pled_harness_i18n::{key, t};
use pled_harness_types::ModelTier;
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, TableLike, Value, value};

use crate::{ConfigError, Paths, file_for_key};

#[cfg(test)]
#[path = "edit_tests.rs"]
mod edit_tests;

/// Set a nested key in the owning split file (`providers.*` →
/// `providers.toml`, `keys.*` → `keybindings.toml`, else `config.toml`),
/// creating the intermediate tables it needs (a parent that is not a table is
/// replaced by one). Everything else in the file is left byte for byte.
pub fn update_config_value(
    paths: &Paths,
    dotted_key: &str,
    value: toml::Value,
) -> Result<(), ConfigError> {
    let Some((parents, last)) = split_key(dotted_key) else {
        return Ok(());
    };
    let file = file_for_key(paths, dotted_key);
    let mut doc = read_document(&file)?.unwrap_or_default();
    let item = to_item(value).map_err(|message| ConfigError::Parse {
        path: file.clone(),
        message,
    })?;

    let mut parent = Parent::Table(doc.as_table_mut());
    for part in parents {
        parent = parent.child(part);
    }
    parent
        .set(last, item)
        .map_err(|message| ConfigError::Parse {
            path: file.clone(),
            message,
        })?;

    write_document(&file, &doc)
}

/// Remove a nested key in the owning split file (same routing as
/// [`update_config_value`]). A missing file, key or intermediate table is a
/// no-op; the rest of the file is left byte for byte.
pub fn remove_config_value(paths: &Paths, dotted_key: &str) -> Result<(), ConfigError> {
    let Some((parents, last)) = split_key(dotted_key) else {
        return Ok(());
    };
    let file = file_for_key(paths, dotted_key);
    let Some(mut doc) = read_document(&file)? else {
        return Ok(());
    };

    let mut current: &mut dyn TableLike = doc.as_table_mut();
    for part in parents {
        match current.get_mut(part).and_then(Item::as_table_like_mut) {
            Some(table) => current = table,
            None => return Ok(()),
        }
    }
    if current.remove(last).is_none() {
        return Ok(());
    }

    write_document(&file, &doc)
}

/// Patch just the endpoint form's fields, never replacing credentials, model
/// pins or other user settings when editing an existing provider.
pub fn update_custom_provider(
    paths: &Paths,
    id: &str,
    base_url: &str,
    default_model: Option<&str>,
    is_new: bool,
) -> Result<(), ConfigError> {
    edit_provider(paths, id, |provider, existed| {
        if is_new && existed {
            return Err(key!("config-provider-exists"));
        }
        if !is_new && !existed {
            return Err(key!("config-provider-gone"));
        }
        if is_new {
            provider.insert("kind", value("openai"));
            provider.insert("catalog", value(true));
        }
        provider.insert("base_url", value(base_url));
        set_optional(provider, "default_model", default_model.map(value));
        Ok(())
    })
}

/// If validation of a new key failed, undo only the unmodified entry made
/// by `update_custom_provider`, never another writer's subsequent edits.
pub fn rollback_custom_provider(
    paths: &Paths,
    id: &str,
    base_url: &str,
    default_model: Option<&str>,
) -> Result<(), ConfigError> {
    edit_provider(paths, id, |provider, _| {
        if provider.len() == 3 + usize::from(default_model.is_some())
            && provider.get("kind").and_then(Item::as_str) == Some("openai")
            && provider.get("catalog").and_then(Item::as_bool) == Some(true)
            && provider.get("base_url").and_then(Item::as_str) == Some(base_url)
            && provider.get("default_model").and_then(Item::as_str) == default_model
        {
            provider.clear();
        }
        Ok(())
    })
}

/// Save the provider flag and (when selected) one model's pins in one write.
/// `None` resets a field; no model selected leaves the whole list untouched.
pub fn update_provider_overrides(
    paths: &Paths,
    id: &str,
    zdr: Option<bool>,
    model: Option<(&str, Option<ModelTier>, Option<bool>)>,
) -> Result<(), ConfigError> {
    edit_provider(paths, id, |provider, _| {
        set_optional(provider, "zdr", zdr.map(value));
        if let Some((model, tier, pin)) = model {
            update_model(provider, model, tier, pin)?;
        }
        Ok(())
    })
}

fn edit_provider(
    paths: &Paths,
    id: &str,
    edit: impl FnOnce(&mut dyn TableLike, bool) -> Result<(), &'static str>,
) -> Result<(), ConfigError> {
    let path = paths.providers_file();
    let mut doc = read_document(&path)?.unwrap_or_default();
    let invalid = |reason| ConfigError::ProviderEdit {
        path: path.clone(),
        id: id.to_owned(),
        reason,
    };
    let providers = doc
        .entry("providers")
        .or_insert_with(implicit_table)
        .as_table_like_mut()
        .ok_or_else(|| invalid(key!("config-providers-table")))?;
    let existed = providers.contains_key(id);
    if !existed {
        providers.insert(id, Item::Table(Table::new()));
    }
    let provider = providers
        .get_mut(id)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| invalid(key!("config-provider-table")))?;
    edit(provider, existed).map_err(invalid)?;
    if provider.is_empty() {
        providers.remove(id);
    }
    write_document(&path, &doc)
}

fn set_optional(table: &mut dyn TableLike, key: &str, item: Option<Item>) {
    if let Some(item) = item {
        table.insert(key, item);
    } else {
        table.remove(key);
    }
}

/// Keep both TOML spellings: `[[providers.p.models]]` and `models = [{…}]`.
fn update_model(
    provider: &mut dyn TableLike,
    id: &str,
    tier: Option<ModelTier>,
    zdr: Option<bool>,
) -> Result<(), &'static str> {
    let reset = tier.is_none() && zdr.is_none();
    // In a static list an id alone is a model declaration, not just an override.
    let catalog = provider
        .get("catalog")
        .and_then(Item::as_bool)
        .unwrap_or(false)
        || !provider.contains_key("base_url");
    if !provider.contains_key("models") {
        if reset {
            return Ok(());
        }
        provider.insert("models", value(Array::new()));
    }
    let patch = |row: &mut dyn TableLike| {
        set_optional(row, "tier", tier.map(|t| value(t.as_str())));
        set_optional(row, "zdr", zdr.map(value));
        reset && catalog && row.len() == 1
    };
    let empty = match provider.get_mut("models") {
        Some(Item::ArrayOfTables(rows)) => {
            let found = rows
                .iter_mut()
                .enumerate()
                .find(|(_, row)| row.get("id").and_then(Item::as_str) == Some(id));
            if let Some((i, row)) = found {
                if patch(row) {
                    rows.remove(i);
                }
            } else if !reset {
                let mut row = Table::new();
                row.insert("id", value(id));
                patch(&mut row);
                rows.push(row);
            }
            rows.is_empty()
        }
        Some(Item::Value(Value::Array(rows))) => {
            let found = rows
                .iter_mut()
                .enumerate()
                .filter_map(|(i, row)| Some((i, row.as_inline_table_mut()?)))
                .find(|(_, row)| row.get("id").and_then(Value::as_str) == Some(id));
            if let Some((i, row)) = found {
                if patch(row) {
                    rows.remove(i);
                }
            } else if !reset {
                let mut row = InlineTable::new();
                row.insert("id", id.into());
                patch(&mut row);
                rows.push(row);
            }
            rows.is_empty()
        }
        _ => return Err(key!("config-models-array")),
    };
    if empty {
        provider.remove("models");
    }
    Ok(())
}

/// `a.b.c` → (`[a, b]`, `c`); `None` for the empty key.
fn split_key(dotted_key: &str) -> Option<(Vec<&str>, &str)> {
    if dotted_key.is_empty() {
        return None;
    }
    let mut parts: Vec<&str> = dotted_key.split('.').collect();
    let last = parts.pop()?;
    Some((parts, last))
}

/// The table a key is written into. An inline table (`a = { b = 1 }`) can
/// only hold values: everything placed in it — a missing intermediate, a
/// table value — goes in as an inline value, or the encoder would drop it.
enum Parent<'a> {
    Table(&'a mut Table),
    Inline(&'a mut InlineTable),
}

impl<'a> Parent<'a> {
    /// The table under `key`, created when missing; a value that is not a
    /// table is replaced by one.
    fn child(self, key: &str) -> Parent<'a> {
        match self {
            Parent::Table(table) => {
                let entry = table.entry(key).or_insert_with(implicit_table);
                if !entry.is_table() && !entry.is_inline_table() {
                    *entry = implicit_table();
                }
                match entry {
                    Item::Value(Value::InlineTable(inline)) => Parent::Inline(inline),
                    Item::Table(table) => Parent::Table(table),
                    // Provably impossible: anything else was replaced by a
                    // standard table just above.
                    Item::None | Item::Value(_) | Item::ArrayOfTables(_) => {
                        unreachable!("a table was just put here")
                    }
                }
            }
            Parent::Inline(inline) => {
                let entry = inline.get_or_insert(key, InlineTable::new());
                if !entry.is_inline_table() {
                    *entry = Value::InlineTable(InlineTable::new());
                }
                match entry {
                    Value::InlineTable(inline) => Parent::Inline(inline),
                    // Provably impossible: anything else was replaced by an
                    // inline table just above.
                    _ => unreachable!("an inline table was just put here"),
                }
            }
        }
    }

    /// Put `item` at `key`. An existing entry is replaced in place, keeping
    /// its formatting: `insert` would reset the key's decor, which holds the
    /// comment lines above it, so the old value's decor (spacing, trailing
    /// comment) — or the old table's decor and position — moves onto the new
    /// one. An existing value stays a value (`x = { .. }` is not turned into
    /// an `[x]` section) and inside an inline table everything is a value.
    fn set(self, key: &str, item: Item) -> Result<(), String> {
        match self {
            Parent::Table(table) => match table.get_mut(key) {
                Some(slot) => replace(slot, item),
                None => {
                    table.insert(key, item);
                    Ok(())
                }
            },
            Parent::Inline(inline) => {
                let mut value = into_value(item)?;
                match inline.get_mut(key) {
                    Some(slot) => {
                        *value.decor_mut() = slot.decor().clone();
                        *slot = value;
                    }
                    None => {
                        inline.insert(key, value);
                    }
                }
                Ok(())
            }
        }
    }
}

/// Replace a standard table's entry with `item`, keeping its formatting.
fn replace(slot: &mut Item, item: Item) -> Result<(), String> {
    let new = match (&*slot, item) {
        (Item::Table(old), Item::Table(mut new)) => {
            *new.decor_mut() = old.decor().clone();
            if let Some(position) = old.position() {
                new.set_position(position);
            }
            Item::Table(new)
        }
        (Item::Value(old), item) => {
            let mut value = into_value(item)?;
            *value.decor_mut() = old.decor().clone();
            Item::Value(value)
        }
        (Item::None | Item::Table(_) | Item::ArrayOfTables(_), item) => item,
    };
    *slot = new;
    Ok(())
}

/// `item` as an inline value; tables become inline tables.
fn into_value(item: Item) -> Result<Value, String> {
    item.into_value().map_err(|_| t!("config-empty-item"))
}

/// A table created on the way to a key: no `[a]` header of its own when it
/// only holds sub-tables.
fn implicit_table() -> Item {
    let mut table = Table::new();
    table.set_implicit(true);
    Item::Table(table)
}

/// A `toml::Value` as a document item: a table becomes a `[table]` section,
/// anything else its inline TOML spelling.
fn to_item(value: toml::Value) -> Result<Item, String> {
    match value {
        toml::Value::Table(entries) => {
            let mut table = Table::new();
            for (key, value) in entries {
                table.insert(&key, to_item(value)?);
            }
            Ok(Item::Table(table))
        }
        other => other
            .to_string()
            .parse::<toml_edit::Value>()
            .map(Item::Value)
            .map_err(|e| e.to_string()),
    }
}

fn read_document(path: &Path) -> Result<Option<DocumentMut>, ConfigError> {
    match std::fs::read_to_string(path) {
        Ok(text) => text
            .parse::<DocumentMut>()
            .map(Some)
            .map_err(|e| ConfigError::Parse {
                path: path.to_path_buf(),
                message: e.to_string(),
            }),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(ConfigError::Read {
            path: path.to_path_buf(),
            source: err,
        }),
    }
}

/// Write `doc` atomically: a temp file next to the file, flushed to disk, then
/// renamed over it and the directory synced — a crash mid-write leaves the old
/// file, never half of a new one. An existing file's permissions carry over (a
/// `providers.toml` holding keys stays private). A symlinked config (dotfiles)
/// is written through: the link's target is replaced, the link survives.
fn write_document(path: &Path, doc: &DocumentMut) -> Result<(), ConfigError> {
    let write_err = |source| ConfigError::Write {
        path: path.to_path_buf(),
        source,
    };
    // Renaming over `path` itself would replace a symlink with a plain file.
    // A missing file (or a dangling link) has nothing to resolve.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let path = target.as_path();
    // A bare file name has the empty path as its parent.
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(dir).map_err(write_err)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let result = (|| {
        let mut file = std::fs::File::create(&tmp)?;
        file.write_all(doc.to_string().as_bytes())?;
        file.sync_all()?;
        if let Ok(meta) = std::fs::metadata(path) {
            std::fs::set_permissions(&tmp, meta.permissions())?;
        }
        std::fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return result.map_err(write_err);
    }
    // The rename lives in the directory entry: sync it too, or a crash can
    // bring back the old file. The write itself already succeeded.
    if let Err(err) = std::fs::File::open(dir).and_then(|d| d.sync_all()) {
        log::warn!("config write: syncing {} failed: {err}", dir.display());
    }
    Ok(())
}
