//! The check of a resource's map documents without the game: the schema and the limits that `dlmp.load_map` checks, the
//! ids the document names (an object's parent and material sources, a checkpoint's next, the rules of its scenario) and
//! the resource models its objects use.

use std::path::Path;

use crate::maps::{self, MapModel};

/// What is wrong with one map; nothing when it loads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapCheck {
    pub map: String,
    pub problems: Vec<String>,
}

/// Checks the map `map` of the resource `resource` installed under `root`, or every map in its `maps` folder.
pub fn check(root: &Path, resource: &str, map: Option<&str>) -> Result<Vec<MapCheck>, String> {
    let Some(dir) = super::installed_resource(root, resource) else {
        return Err(format!("no resource '{resource}' in {}", root.display()));
    };
    let names = match map {
        Some(map) => vec![map.to_string()],
        None => maps::list_documents(&dir),
    };
    if names.is_empty() {
        return Err(format!("resource '{resource}' has no maps/*.toml"));
    }
    Ok(names
        .into_iter()
        .map(|map| MapCheck {
            problems: problems(root, &dir, &map),
            map,
        })
        .collect())
}

/// The checks as the command line and the MCP server show them.
pub fn text(resource: &str, checks: &[MapCheck]) -> String {
    let mut out = String::new();
    for check in checks {
        if check.problems.is_empty() {
            out.push_str(&format!("{resource}/maps/{}.toml: ok\n", check.map));
        } else {
            out.push_str(&format!("{resource}/maps/{}.toml:\n", check.map));
            for problem in &check.problems {
                out.push_str(&format!("  {problem}\n"));
            }
        }
    }
    out
}

fn problems(root: &Path, dir: &Path, map: &str) -> Vec<String> {
    let document = match maps::read_document(dir, map, false).and_then(|table| maps::parse_document(&table)) {
        Ok(document) => document,
        // The parse stops at the first problem: what follows it is unchecked.
        Err(e) => return vec![e],
    };
    let mut problems = Vec::new();
    if let Some(scenario) = &document.scenario {
        for (rule, why) in maps::broken_rules(scenario, &document) {
            problems.push(format!("scenario rule '{}': {why}", scenario.rules[rule].id));
        }
    }
    for object in &document.objects {
        if let MapModel::Resource { resource, model } = &object.model {
            let owner = root.join(resource);
            match crate::resource::declared_models(&owner) {
                Ok(models) => match models.iter().find(|(name, _)| name == model) {
                    Some((_, mesh)) if owner.join(mesh).is_file() => {}
                    Some((_, mesh)) => problems.push(format!(
                        "object '{}': the mesh '{mesh}' of the model '{resource}/{model}' is missing",
                        object.id
                    )),
                    None => problems.push(format!(
                        "object '{}': resource '{resource}' declares no model '{model}'",
                        object.id
                    )),
                },
                Err(_) => problems.push(format!(
                    "object '{}': no resource '{resource}' for the model '{model}'",
                    object.id
                )),
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    // A resource `res` with one model `crate` and the map `town`, under a fresh root.
    fn root_with(map: &str) -> crate::test_support::TempDir {
        let root = crate::test_support::TempDir::new("map-check");
        let dir = root.0.join("res");
        std::fs::create_dir_all(dir.join("maps")).expect("dirs");
        std::fs::write(
            dir.join("resource.toml"),
            "name = \"res\"\ntype = \"gamemode\"\n[server]\nscripts = [\"server.lua\"]\n\
             [models.crate]\nmesh = \"crate.glb\"\nbase = 1271\n",
        )
        .expect("manifest");
        std::fs::write(dir.join("crate.glb"), b"glTF").expect("mesh");
        std::fs::write(dir.join("maps").join("town.toml"), map).expect("map");
        root
    }

    #[test]
    fn a_sound_map_passes() {
        let root = root_with(
            "version = 1\n[[object]]\nid = \"box\"\nmodel = \"res/crate\"\npos = [0.0, 0.0, 3.0]\nrot = [0.0, 0.0, 0.0]\n",
        );
        let checks = check(&root.0, "res", None).expect("checked");
        assert_eq!(
            checks,
            vec![MapCheck {
                map: "town".to_string(),
                problems: vec![]
            }]
        );
        assert_eq!(text("res", &checks), "res/maps/town.toml: ok\n");
    }

    #[test]
    fn a_broken_reference_is_reported() {
        let root = root_with(
            "version = 2\n\
             [[object]]\nid = \"box\"\nmodel = \"res/barrel\"\npos = [0.0, 0.0, 3.0]\n\
             rot = [0.0, 0.0, 0.0]\n\
             [[scenario.rule]]\nid = \"r1\"\nwhen = { event = \"zone_enter\", entity = \"gate\" }\n\
             do = [{ action = \"signal\", name = \"opened\" }]\n",
        );
        let checks = check(&root.0, "res", Some("town")).expect("checked");
        let problems = &checks[0].problems;
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems[0].starts_with("scenario rule 'r1': "), "{problems:?}");
        assert!(problems[0].contains("gate"), "{problems:?}");
        assert_eq!(problems[1], "object 'box': resource 'res' declares no model 'barrel'");
    }

    #[test]
    fn a_missing_mesh_is_reported() {
        let root = root_with(
            "version = 1\n[[object]]\nid = \"box\"\nmodel = \"res/crate\"\npos = [0.0, 0.0, 3.0]\nrot = [0.0, 0.0, 0.0]\n",
        );
        std::fs::remove_file(root.0.join("res").join("crate.glb")).expect("mesh");
        let checks = check(&root.0, "res", None).expect("checked");
        assert_eq!(
            checks[0].problems,
            vec!["object 'box': the mesh 'crate.glb' of the model 'res/crate' is missing".to_string()]
        );
    }

    #[test]
    fn a_parse_error_and_a_missing_map_are_reported() {
        let root = root_with(
            "version = 1\n[[object]]\nid = \"a\"\nmodel = 1271\npos = [0.0, 0.0, 3.0]\nrot = [0.0, 0.0, 0.0]\nparent = \"b\"\n",
        );
        let checks = check(&root.0, "res", None).expect("checked");
        assert_eq!(checks[0].problems.len(), 1, "{checks:?}");
        assert!(checks[0].problems[0].contains("'b'"), "{checks:?}");
        let missing = check(&root.0, "res", Some("nowhere")).expect("checked");
        assert!(missing[0].problems[0].starts_with("no map 'nowhere'"), "{missing:?}");
        assert!(check(&root.0, "other", None).is_err());
    }
}
