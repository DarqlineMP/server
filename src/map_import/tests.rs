use super::*;

fn objects(document: &toml::Table) -> Vec<&toml::Table> {
    document
        .get("object")
        .and_then(toml::Value::as_array)
        .map(|list| list.iter().filter_map(toml::Value::as_table).collect())
        .unwrap_or_default()
}

fn removals(document: &toml::Table) -> Vec<&toml::Table> {
    document
        .get("building_removal")
        .and_then(toml::Value::as_array)
        .map(|list| list.iter().filter_map(toml::Value::as_table).collect())
        .unwrap_or_default()
}

fn floats(value: Option<&toml::Value>) -> Vec<f64> {
    value
        .and_then(toml::Value::as_array)
        .expect("a list")
        .iter()
        .map(|v| v.as_float().expect("a float"))
        .collect()
}

fn lines_of(report: &Report, kind: NoteKind, reason: &str) -> Vec<usize> {
    report
        .notes
        .iter()
        .find(|n| n.kind == kind && n.reason.contains(reason))
        .map(|n| n.lines.clone())
        .unwrap_or_default()
}

const PAWN: &str = r#"#include <a_samp>
// CreateObject(1337, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0); in a comment
new tmpobjid;
public OnGameModeInit()
{
    tmpobjid = CreateDynamicObject(1337, 100.5, -200.25, 10.0, 15.0, 0.0, 90.0, -1, 3, -1, 150.0, 150.0);
    SetDynamicObjectMaterial(tmpobjid, 0, 10101, "white", "white", 0x00000000);
    CreateObject(19377, 0.0, 0.0, 3.0, 0.0, 90.0, 0.0);
    CreateObject(1225, 1.0, 2.0, 3.0, 0.0, 0.0, 4000.0, 2000.0);
    /* CreateObject(1337,
       0.0, 0.0, 0.0, 0.0, 0.0, 0.0); */
    CreateDynamicObject(
        1337, 5.0, 6.0, 7.0,
        0.0, 0.0, 0.0, .worldid = 5, .interiorid = 0);
    CreateObject(1337, 1.0, 2.0, object_z, 0.0, 0.0, 0.0);
    CreateObject(1337, 90000.0, 0.0, 0.0, 0.0, 0.0, 0.0);
    SetObjectMaterialText(tmpobjid, "a;b{", 0);
    AddStaticVehicle(411, 0.0, 0.0, 3.0, 0.0, 1, 1);
    print("loaded");
    return 1;
}

public OnPlayerConnect(playerid)
{
    RemoveBuildingForPlayer(playerid, 17697, 2494.3, -1696.2, 17.1, 0.25);
    RemoveBuildingForPlayer(playerid, 785, 2494.3, -1696.2, 17.1, 0.25);
    RemoveBuildingForPlayer(playerid, -1, 0.0, 0.0, 0.0, 20.0);
    RemoveBuildingForPlayer(playerid, -1, 0.0, 0.0, 0.0, 300.0);
    return 1;
}
"#;

#[test]
fn pawn_objects_and_removals_become_a_map() {
    let (document, report) = convert(PAWN, None).expect("convert");
    let objects = objects(&document);
    assert_eq!(report.objects, 3);
    assert_eq!(objects.len(), 3);

    let first = objects[0];
    assert_eq!(first["id"].as_str(), Some("o1"));
    assert_eq!(first["model"].as_integer(), Some(1337));
    assert_eq!(floats(first.get("pos")), [100.5, -200.25, 10.0]);
    // Degrees in the order the source gives them: the map turns objects as both sources do.
    assert_eq!(floats(first.get("rot")), [15.0, 0.0, 90.0]);
    assert_eq!(first["interior"].as_integer(), Some(3));
    assert_eq!(first["stream_distance"].as_float(), Some(150.0));

    let second = objects[1];
    assert_eq!(second["model"].as_integer(), Some(1225));
    assert_eq!(
        floats(second.get("rot")),
        [0.0, 0.0, 40.0],
        "a turn past the format's bound wraps"
    );
    assert_eq!(second["stream_distance"].as_float(), Some(1500.0));
    assert!(!second.contains_key("interior"), "every interior goes to interior 0");

    let third = objects[2];
    assert_eq!(
        floats(third.get("pos")),
        [5.0, 6.0, 7.0],
        "named arguments and a call over lines"
    );
    assert!(!third.contains_key("interior"));

    let removals = removals(&document);
    assert_eq!(report.removals, 2);
    assert_eq!(removals[0]["model"].as_integer(), Some(17697));
    assert_eq!(removals[0]["radius"].as_float(), Some(0.25));
    assert!(!removals[1].contains_key("model"), "-1 removes every model");
    assert_eq!(
        report.every_interior, 3,
        "CreateObject and RemoveBuildingForPlayer are in every interior"
    );
    assert_eq!(report.every_world, 4, "all but the object of world 5");

    crate::maps::parse_document(&document).expect("the result is a valid map");
}

#[test]
fn pawn_lines_left_out_are_reported_with_their_reason() {
    let (_, report) = convert(PAWN, None).expect("convert");
    let skipped = |reason| lines_of(&report, NoteKind::Skipped, reason);
    let changed = |reason| lines_of(&report, NoteKind::Changed, reason);
    assert_eq!(skipped("materials and text"), [7, 17]);
    assert_eq!(skipped("18631..19999"), [8]);
    assert_eq!(skipped("not a number literal"), [15]);
    assert_eq!(skipped("outside the world"), [16]);
    assert_eq!(skipped("vehicles"), [18]);
    assert_eq!(skipped("print is not part of a mapping"), [19]);
    assert_eq!(skipped("LOD"), [26]);
    assert_eq!(skipped("radius"), [28]);
    assert_eq!(changed("virtual world"), [12]);
    assert_eq!(changed("capped"), [9]);
    assert!(
        report.notes.iter().all(|n| !n.lines.contains(&2)),
        "comments are not code"
    );
    let skipped_first = report.notes.iter().take_while(|n| n.kind == NoteKind::Skipped).count();
    assert!(
        report.notes[skipped_first..]
            .iter()
            .all(|n| n.kind == NoteKind::Changed)
    );
}

#[test]
fn every_interior_goes_where_the_import_is_told() {
    let (document, _) = convert(
        "CreateObject(1337, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0);\nCreateDynamicObject(1337, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0, -1, 2);",
        Some(7),
    )
    .expect("convert");
    let objects = objects(&document);
    assert_eq!(objects[0]["interior"].as_integer(), Some(7));
    assert_eq!(objects[1]["interior"].as_integer(), Some(2), "a given interior stays");
}

const MAP_XML: &str = r#"<?xml version="1.0"?>
<map edf:definitions="editor_main">
    <!-- <object model="1337" posX="0" posY="0" posZ="0" /> -->
    <object id="gate &amp; ramp" breakable="true" interior="2" collisions="true" alpha="255" model="1337" doublesided="false" scale="2" dimension="0" posX="10" posY="20" posZ="5" rotX="30" rotY="-20" rotZ="270"></object>
    <object id="glass" alpha="100" collisions="false" doublesided="true" dimension="4" model="1225" posX="1" posY="2"
        posZ="3" rotX="0" rotY="0" rotZ="0" />
    <object id="new" model="19377" posX="1" posY="2" posZ="3" rotX="0" rotY="0" rotZ="0" />
    <object id="axes" model="1337" scaleX="2" scaleY="1" posX="1" posY="2" posZ="3" />
    <object id="broken" model="1337" posX="x" posY="2" posZ="3" />
    <removeWorldObject id="removeWorldObject (1)" radius="0.25" interior="0" model="17697" lodModel="17899" posX="2494.3" posY="-1696.2" posZ="17.1" rotX="0" rotY="0" rotZ="0"></removeWorldObject>
    <removeWorldObject radius="10" interior="-1" model="-1" posX="0" posY="0" posZ="0" />
    <vehicle id="car" model="411" posX="0" posY="0" posZ="3" />
    <marker id="m" type="cylinder" posX="0" posY="0" posZ="3" />
</map>
"#;

#[test]
fn map_xml_objects_and_removals_become_a_map() {
    let (document, report) = convert(MAP_XML, None).expect("convert");
    let objects = objects(&document);
    assert_eq!(objects.len(), 3);
    let gate = objects[0];
    assert_eq!(gate["name"].as_str(), Some("gate & ramp"));
    assert_eq!(gate["interior"].as_integer(), Some(2));
    assert_eq!(gate["scale"].as_float(), Some(2.0));
    assert_eq!(floats(gate.get("rot")), [30.0, -20.0, 270.0]);
    assert!(!objects[1].contains_key("interior"));
    assert!(!gate.contains_key("collision"), "collision stays on by default");
    assert_eq!(objects[1]["collision"].as_bool(), Some(false));
    assert!(!objects[2].contains_key("scale"), "a scale by axis is dropped");

    let removals = removals(&document);
    assert_eq!(removals.len(), 2);
    assert_eq!(removals[0]["model"].as_integer(), Some(17697));
    assert!(!removals[1].contains_key("model"));
    assert_eq!(report.every_interior, 1);
    assert_eq!(report.every_world, 2, "a world model removal reaches every dimension");

    let skipped = |reason| lines_of(&report, NoteKind::Skipped, reason);
    let changed = |reason| lines_of(&report, NoteKind::Changed, reason);
    assert_eq!(skipped("18631..19999"), [7]);
    assert_eq!(skipped("missing or not a number"), [9]);
    assert_eq!(skipped("vehicles"), [12]);
    assert_eq!(skipped("<marker>"), [13]);
    assert_eq!(changed("transparency"), [5]);
    assert_eq!(changed("double-sided"), [5]);
    assert_eq!(changed("virtual world"), [5]);
    assert_eq!(changed("by axis"), [8]);

    crate::maps::parse_document(&document).expect("the result is a valid map");
}

#[test]
fn a_broken_map_xml_fails_with_its_line() {
    let err = convert("<map>\n<object model=\"1\n", None).expect_err("broken");
    assert!(err.starts_with("line 2:"), "{err}");
    let err = convert("<map>\n<!-- open\n", None).expect_err("broken");
    assert!(err.starts_with("line 2:"), "{err}");
}

#[test]
fn import_writes_the_map_and_keeps_an_existing_one() {
    let dir = std::env::temp_dir().join(format!("dlmp_map_import_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("fixture");
    let report = import(&dir, "imported", PAWN, None).expect("import");
    assert_eq!(report.objects, 3);
    let read = crate::maps::read_document(&dir, "imported", false).expect("read");
    crate::maps::parse_document(&read).expect("valid");
    let err = import(&dir, "imported", PAWN, None).expect_err("exists");
    assert!(err.message.contains("already has a map"), "{err}");
    let err = import(&dir, "empty", "SendClientMessage(playerid, -1, \"hi\");\n", None).expect_err("empty");
    assert!(err.message.contains("nothing to import"), "{err}");
    let report = err.report.expect("the report of what was left out");
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    assert_eq!(report.notes[0].lines, vec![1]);
    assert!(
        crate::maps::read_document(&dir, "empty", false).is_err(),
        "no map is written"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn weapon_models_are_imported_as_objects_but_not_as_building_removals() {
    let source = "CreateObject(355, 1.0, 2.0, 3.0, 0.0, 0.0, 90.0);\n\
                  RemoveBuildingForPlayer(playerid, 355, 1.0, 2.0, 3.0, 5.0);\n";
    let (document, report) = convert(source, None).expect("convert");
    assert_eq!(objects(&document)[0]["model"].as_integer(), Some(355));
    assert_eq!(report.removals, 0);
    assert_eq!(report.notes.len(), 1, "{:?}", report.notes);
    assert_eq!(report.notes[0].lines, vec![2]);
    crate::maps::parse_document(&document).expect("the map is valid");
}

#[test]
fn a_map_xml_with_a_byte_order_mark_is_still_xml() {
    let text = format!("{}{MAP_XML}", '\u{feff}');
    let (document, report) = convert(&text, None).expect("convert");
    assert_eq!(objects(&document).len(), 3);
    assert_eq!(report.removals, 2);
}

#[test]
fn map_xml_scale_by_axis_counts_when_the_axes_agree() {
    let (document, report) = convert(
        r#"<map><object model="1337" scaleX="2" scaleY="2" scaleZ="2" posX="1" posY="2" posZ="3" /></map>"#,
        None,
    )
    .expect("convert");
    assert_eq!(objects(&document)[0]["scale"].as_float(), Some(2.0));
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

#[test]
fn pawn_statements_may_leave_out_semicolons() {
    let source = "public OnGameModeInit()\n{\n    CreateObject(1337, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0)\n    \
                  CreateDynamicObject(1337, 4.0, 5.0, 6.0, 0.0, 0.0, 0.0, .drawdistance = 80.0)\n}\n";
    let (document, report) = convert(source, None).expect("convert");
    let objects = objects(&document);
    assert_eq!(objects.len(), 2);
    assert_eq!(
        objects[1]["stream_distance"].as_float(),
        Some(80.0),
        "the draw distance stands in for a missing stream distance"
    );
    assert!(
        report.notes.is_empty(),
        "a function header is no call: {:?}",
        report.notes
    );
}

#[test]
fn a_last_call_without_a_semicolon_or_a_newline_is_read() {
    let (document, _) = convert("CreateObject(1337, 1.0, 2.0, 3.0, 0.0, 0.0, 0.0)", None).expect("convert");
    assert_eq!(objects(&document).len(), 1);
}

#[test]
fn number_literals() {
    assert_eq!(number("-1"), Some(-1.0));
    assert_eq!(number(" - 2.5 "), Some(-2.5));
    assert_eq!(number("0x1F"), Some(31.0));
    assert_eq!(number("1.5e2"), Some(150.0));
    assert_eq!(number(".5"), Some(0.5));
    assert_eq!(number("inf"), None);
    assert_eq!(number("NaN"), None);
    assert_eq!(number("object_z"), None);
    assert_eq!(number(""), None);
    assert_eq!(integer("1337"), Some(1337));
    assert_eq!(integer("1.5"), None);
}
