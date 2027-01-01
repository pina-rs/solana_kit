//! Generated manifests use the same published framework release as the released adapter fixture.
use super::Result;

/// The framework release used by the generated app.
pub(super) const VERSION: &str = "=0.5.2";
const ADAPTER_VERSION: &str = "=0.5.2";
/// Framework crates the generated app reaches only transitively. Published
/// patch releases after 0.5.2 move parts of this graph together, so pin these
/// explicitly to [`VERSION`] and keep the generated app on one framework release.
pub(super) const TRANSITIVE_PINS: [&str; 26] = [
    "leptoskit_animation",
    "leptoskit_apm",
    "leptoskit_axum",
    "leptoskit_canvas",
    "leptoskit_codepush",
    "leptoskit_config",
    "leptoskit_db",
    "leptoskit_db_macros",
    "leptoskit_db_schema",
    "leptoskit_devtools_protocol",
    "leptoskit_email",
    "leptoskit_gpu",
    "leptoskit_l10n",
    "leptoskit_log",
    "leptoskit_macros",
    "leptoskit_mcp_macros",
    "leptoskit_plugin",
    "leptoskit_reactive",
    "leptoskit_rive",
    "leptoskit_rive_runtime",
    "leptoskit_router_macros",
    "leptoskit_rpc_codegen",
    "leptoskit_rpc_macros",
    "leptoskit_trace",
    "leptoskit_wire",
    "leptoskit_yoga",
];
const SOURCE_KEYS: [&str; 8] = [
    "git",
    "path",
    "rev",
    "branch",
    "tag",
    "registry",
    "registry-index",
    "workspace",
];

/// Refuse a generated manifest unless every framework declaration already
/// selects the reviewed registry release. A different version or source means
/// the generator checkout and the released adapter disagree, so it is reviewed rather than
/// silently rewritten.
pub(super) fn verify_generated(contents: &str) -> Result<()> {
    let manifest: toml::Table = contents.parse()?;

    if manifest.contains_key("patch") || manifest.contains_key("replace") {
        return Err("generated consumer must not use Cargo source overrides".into());
    }

    if !framework_dependencies(&manifest)?.iter().all(same_source) {
        return Err("review the generated framework dependency before changing its source".into());
    }

    Ok(())
}

/// Every framework declaration in a manifest: its own dependency sections,
/// `[workspace.dependencies]` and each `[target.*]` table.
fn framework_dependencies(manifest: &toml::Table) -> Result<Vec<(&str, &toml::Table)>> {
    let mut selected = Vec::new();
    collect_dependencies(manifest, &mut selected)?;

    if let Some(workspace) = manifest.get("workspace") {
        let workspace = workspace
            .as_table()
            .ok_or("expected a Cargo workspace table")?;
        collect_dependencies(workspace, &mut selected)?;
    }

    if let Some(targets) = manifest.get("target") {
        for target in targets
            .as_table()
            .ok_or("expected Cargo target tables")?
            .values()
        {
            let target = target.as_table().ok_or("expected a Cargo target table")?;
            collect_dependencies(target, &mut selected)?;
        }
    }

    Ok(selected)
}

/// Inspect Cargo's dependency sections, including renamed packages. Metadata
/// must never satisfy a required declaration or hide a different source.
fn collect_dependencies<'a>(
    manifest: &'a toml::Table,
    selected: &mut Vec<(&'a str, &'a toml::Table)>,
) -> Result<()> {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        let Some(dependencies) = manifest.get(section) else {
            continue;
        };

        for (name, dependency) in dependencies
            .as_table()
            .ok_or("expected Cargo dependencies")?
        {
            let package = dependency
                .get("package")
                .and_then(toml::Value::as_str)
                .unwrap_or(name);

            // Select by either name so a framework key cannot alias another crate.
            if is_framework(name) || is_framework(package) {
                selected.push((
                    package,
                    dependency
                        .as_table()
                        .ok_or("framework requires an explicit registry source")?,
                ));
            }
        }
    }

    Ok(())
}

fn is_framework(package: &str) -> bool {
    package == "solana_kit_leptoskit" || package == "leptoskit" || package.starts_with("leptoskit_")
}

fn same_source((name, dependency): &(&str, &toml::Table)) -> bool {
    let version = if *name == "solana_kit_leptoskit" {
        ADAPTER_VERSION
    } else {
        VERSION
    };
    let package = dependency.get("package").map(toml::Value::as_str);

    dependency.get("version").and_then(toml::Value::as_str) == Some(version)
        && package.is_none_or(|package| package.is_some_and(is_framework))
        && SOURCE_KEYS.iter().all(|key| !dependency.contains_key(*key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_patch_tables_with_equivalent_toml_spellings() {
        for source in [
            "[ patch . \"https://github.com/leptoskit/leptoskit\" ]\nexample = { path = \"other\" }\n",
            "[\"patch\".crates-io]\nexample = { path = \"other\" }\n",
            "patch = { crates-io = { example = { path = \"other\" } } }\n",
        ] {
            assert!(
                verify_generated(source).is_err(),
                "accepted an alternate patch table"
            );
        }
    }

    #[test]
    fn rejects_legacy_replace_tables() {
        for source in [
            "[replace]\n\"leptoskit_bridge:0.1.0\" = { path = \"other\" }\n",
            "\"replace\" = { \"leptoskit_bridge:0.1.0\" = { path = \"other\" } }\n",
        ] {
            assert!(
                verify_generated(source).is_err(),
                "accepted a Cargo replacement"
            );
        }
    }

    #[test]
    fn accepts_generated_dependencies_on_the_reviewed_release() {
        let manifest = concat!(
            "[dependencies]\n",
            "leptoskit = { version = \"=0.5.2\", default-features = false, ",
            "features = [\"guest\"] }\nsolana_kit_leptoskit = { version = \"=0.5.2\" }\n",
            "renamed = { package = \"leptoskit_bridge\", version = \"=0.5.2\" }\n",
            "[build-dependencies]\n",
            "leptoskit_build = { version = \"=0.5.2\", default-features = false }\n",
            "[target.'cfg(target_os = \"ios\")'.dependencies]\n",
            "leptoskit_bridge_ffi = { version = \"=0.5.2\", features = [\"app\"] }\n",
        );
        assert!(verify_generated(manifest).is_ok());
    }

    #[test]
    fn refuses_other_releases_and_unreviewed_framework_sources() {
        for dependency in [
            "solana_kit_leptoskit = { version = \"=0.5.0\" }",
            "solana_kit_leptoskit = { version = \"=0.5.2\", path = \"sdk\" }",
            "solana_kit_leptoskit = { version = \"=0.2.1\" }",
            "solana_kit_leptoskit = { version = \"=0.3.0\" }",
            "leptoskit = { version = \"=0.3.0\", default-features = false }",
            "leptoskit = { version = \"0.4.0\", default-features = false }",
            "leptoskit = \"=0.4.0\"",
            "leptoskit = { version = \"=0.5.0\", default-features = false }",
            "leptoskit = { version = \"=0.5.2\", path = \"framework\" }",
            "leptoskit = { version = \"=0.5.2\", git = \"other\" }",
            "leptoskit = { path = \"framework\" }",
            "leptoskit = { workspace = true }",
            "renamed = { package = \"leptoskit\", version = \"=0.3.0\" }",
            "leptoskit = { package = \"other\", version = \"=0.5.2\" }",
            "leptoskit_bridge = { package = 3, version = \"=0.5.2\" }",
        ] {
            for section in [
                "[dependencies]",
                "[workspace.dependencies]",
                "[target.'cfg(unix)'.build-dependencies]",
            ] {
                let manifest = format!("{section}\n{dependency}\n");
                assert!(verify_generated(&manifest).is_err(), "accepted {manifest}");
            }
        }
    }
}
