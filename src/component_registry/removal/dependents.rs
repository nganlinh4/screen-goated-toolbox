//! Which installed components still need the one being removed.

use std::path::Path;

use anyhow::{Result, bail};

use super::{bounded_directories, component_directory_id, metadata_if_present};
use crate::component_registry::receipt::{ComponentReceipt, RECEIPT_NAME, is_reparse_point};

pub(super) fn installed_dependents(id: &str) -> Result<Vec<String>> {
    dependents_under(&crate::component_registry::components_root(), id)
}

/// Lists installed components that depend on `id`. A component whose own
/// state cannot be read only counts as a dependent when the catalog says it
/// may depend on `id`; it never blocks unrelated removals.
pub(super) fn dependents_under(root: &Path, id: &str) -> Result<Vec<String>> {
    let Some(metadata) = metadata_if_present(root)? else {
        return Ok(Vec::new());
    };
    if !metadata.is_dir() || is_reparse_point(&metadata) {
        bail!("component registry root is not a regular directory");
    }
    let mut dependents = Vec::new();
    for component_root in bounded_directories(root, 256)? {
        let Some(component_id) = component_directory_id(&component_root) else {
            continue;
        };
        if component_id == id {
            continue;
        }
        let depends = installed_component_depends_on(&component_root, &component_id, id)
            .unwrap_or_else(|error| {
                crate::log_info!(
                    "[Components] could not read {component_id} while checking dependents of {id}: {error:#}"
                );
                catalog_declares_dependency(&component_id, id)
            });
        if depends {
            dependents.push(component_id);
        }
    }
    dependents.sort();
    Ok(dependents)
}

fn installed_component_depends_on(
    component_root: &Path,
    component_id: &str,
    id: &str,
) -> Result<bool> {
    let mut unreadable = None;
    for version_root in bounded_directories(component_root, 32)? {
        let receipt = match ComponentReceipt::read(&version_root.join(RECEIPT_NAME)) {
            Ok(receipt)
                if receipt.id == component_id
                    && version_root.file_name().and_then(|name| name.to_str())
                        == Some(receipt.version.as_str()) =>
            {
                receipt
            }
            Ok(_) => {
                unreadable = Some(anyhow::anyhow!(
                    "component receipt does not match its directory"
                ));
                continue;
            }
            Err(error) => {
                unreadable = Some(error);
                continue;
            }
        };
        // A readable version that needs `id` decides the answer even when a
        // sibling version is unreadable.
        if receipt
            .dependencies
            .iter()
            .any(|dependency| dependency == id)
        {
            return Ok(true);
        }
    }
    match unreadable {
        Some(error) => Err(error),
        None => Ok(false),
    }
}

fn catalog_declares_dependency(component_id: &str, id: &str) -> bool {
    crate::component_registry::embedded_catalog()
        .components
        .iter()
        .any(|component| {
            component.id == component_id
                && component
                    .dependencies
                    .iter()
                    .any(|dependency| dependency == id)
        })
}
