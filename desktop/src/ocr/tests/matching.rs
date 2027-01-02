use super::*;

fn scan(lines: &[&str], exits: &Value, transits: &Value, side: &str) -> Value {
    match_panel(&parse_panel(&json!(lines))["rows"], exits, transits, side)
}

fn pairs(items: &Value) -> Value {
    Value::Array(
        items
            .as_array()
            .unwrap()
            .iter()
            .map(|e| json!([e["n"], e["id"]]))
            .collect(),
    )
}

fn customs() -> Value {
    let names = [
        ("Old Gas Station", "scav"),
        ("Railroad to Reserve", "pmc"),
        ("UN Checkpoint", "pmc"),
        ("Administration Gate", "scav"),
        ("RUAF Roadblock", "pmc"),
        ("RUAF Roadblock", "scav"),
        ("Crossroads", "scav"),
        ("Railroad Passage (Flare)", "pmc"),
        ("Railroad to Reserve", "scav"),
        ("Railroad to Port", "scav"),
        ("ZB-1013", "pmc"),
        ("ZB-1011", "pmc"),
        ("Railroad to Tarkov", "scav"),
        ("Trailer Park", "pmc"),
        ("Dorms V-Ex", "pmc"),
        ("Old Gas Station", "pmc"),
        ("ZB-1011", "scav"),
        ("Smugglers' Boat", "pmc"),
        ("Trailer Park", "scav"),
        ("Smugglers' Bunker (ZB-1012)", "pmc"),
    ];
    Value::Array(
        names
            .iter()
            .enumerate()
            .map(|(i, (name, faction))| {
                json!({
                    "id":i, "name":name, "faction":faction
                })
            })
            .collect(),
    )
}

#[test]
fn matches_full_and_damaged_pmc_lists_including_key_and_confidence() {
    for lines in [
        &[
            "EXFIL01 Police Cordon V-Ex",
            "Requires a vehicle",
            "EXFIL02 Emercom Checkpoint ??:??:??",
            "EXFIL03 Nakatani Basement Stairs",
            "EXFIL04 Mira Ave (Flare)",
            "TRANSIT01 Transit to Streets of Tarkov",
        ][..],
        &[
            "EXFILO1 Po1ice Cordon V-Ex",
            "EXFIL02 Emercorn Checkpoint",
            "EXFlL03 Nakatani Basernent Stairs",
            "EX FIL 04 Mira Ave (F.lare)",
            "TRANS1T01 Transit to Streets ot Tarkov",
        ],
    ] {
        let m = scan(lines, &ground_zero(), &streets(), "");
        assert_eq!(
            pairs(&m["exits"]),
            json!([[1, "car"], [2, "emer"], [3, "stairs"], [4, "mira"]])
        );
        assert_eq!(
            m["exits"][3],
            json!({"id":"mira", "key":"Sniper_exit","n":4,"name":"Mira Ave","score":0.98})
        );
        assert_eq!(pairs(&m["transits"]), json!([[1, "1"]]));
        assert_eq!(m["faction"], "pmc");
        assert_eq!(m["unmatched"], json!([]));
        assert_eq!(m["sure"], true);
        assert_eq!(m["transitsSure"], true);
        for e in m["exits"].as_array().unwrap() {
            assert!((0.8..=1.0).contains(&e["score"].as_f64().unwrap()));
        }
    }
}

#[test]
fn tells_exits_with_question_marks_from_the_open_ones() {
    let m = scan(
        &[
            "EXFIL01 Police Cordon V-Ex ??:??:??",
            "EXFIL02 Emercom Checkpoint",
            "EXFIL03 Nakatani Basement Stairs 00:12:34",
        ],
        &ground_zero(),
        &Value::Null,
        "",
    );
    let uncertain = m["exits"].as_array().unwrap().iter();
    let uncertain: Vec<_> = uncertain.map(|e| e["uncertain"] == true).collect();
    assert_eq!(uncertain, [true, false, false]);
    assert_eq!(m["sure"], true);
}

#[test]
fn normalizes_qualifiers_and_attached_status_words() {
    let m = scan(
        &[
            "EXFIL01 Scav Checkpoint",
            "EXFIL02 Pinewood Basement (Co-op)",
            "EXFIL03 Emercom Checkpoint (Co-Op)",
        ],
        &ground_zero(),
        &Value::Null,
        "",
    );
    assert_eq!(
        pairs(&m["exits"]),
        json!([[1, "scav"], [2, "pine"], [3, "emer"]])
    );
    assert_eq!(m["sure"], true);
    assert_eq!(m["faction"], Value::Null);
    let status = scan(
        &[
            "EXFIL01 Emercom Checkpoint CLOSED",
            "TRANSIT01 Streets of Tarkov",
        ],
        &ground_zero(),
        &streets(),
        "",
    );
    assert_eq!(status["exits"][0]["score"], 0.92);
    assert_eq!(status["transits"][0], json!({"id":"1","n":1,"score":0.98}));
}

#[test]
fn uses_unambiguous_names_to_choose_among_duplicate_exits() {
    let transits = json!([
        {"id":"9","name":"Transit to Reserve"}, {"id":"10","name":"Transit to Factory"},
        {"id":"11","name":"Transit to Interchange"}, {"id":"42","name":"Transit to Shoreline"}
    ]);
    let m = scan(
        &[
            "EXFIL01 Trailer Park",
            "EXFIL02 ZB-1011",
            "EXFIL03 ZB-1013",
            "EXFIL04 RUAF Roadblock",
            "EXFIL05 Old Gas Station",
            "EXFIL06 Dorms V-Ex",
            "EXFIL07 Railroad Passage (Flare)",
            "EXFIL08 Smugglers' Boat",
            "TRANSIT01 Transit to Reserve",
            "TRANSIT02 Transit to Factory",
            "TRANSIT03 Transit to Interchange",
            "TRANSIT04 Transit to Shoreline",
        ],
        &customs(),
        &transits,
        "",
    );
    assert_eq!(m["faction"], "pmc");
    assert_eq!(
        pairs(&m["exits"]),
        json!([
            [1, 13],
            [2, 11],
            [3, 10],
            [4, 4],
            [5, 15],
            [6, 14],
            [7, 7],
            [8, 17]
        ])
    );
    assert_eq!(
        pairs(&m["transits"]),
        json!([[1, "9"], [2, "10"], [3, "11"], [4, "42"]])
    );
    assert_eq!(m["sure"], true);
    assert_eq!(m["transitsSure"], true);
}

#[test]
fn reports_candidates_and_honors_an_explicit_character() {
    let lines = [
        "EXFIL01 Trailer Park",
        "EXFIL02 RUAF Roadblock",
        "EXFIL03 Old Gas Station",
    ];
    let unknown = scan(&lines, &customs(), &Value::Null, "unknown");
    assert_eq!(unknown["faction"], Value::Null);
    assert_eq!(unknown["exits"], json!([]));
    assert_eq!(unknown["sure"], false);
    for (i, ids) in [[13, 18], [4, 5], [0, 15]].iter().enumerate() {
        let row = &unknown["unmatched"][i];
        assert_eq!(row["n"], i + 1);
        assert_eq!(row["why"], "ambiguous");
        assert_eq!(row["candidates"], json!(ids));
    }
    let known = scan(&lines, &customs(), &Value::Null, "scav");
    assert_eq!(pairs(&known["exits"]), json!([[1, 18], [2, 5], [3, 0]]));
    assert_eq!(known["sure"], true);
}

#[test]
fn discounts_lookalikes_but_rejects_wrong_digits() {
    let gates = json!([
        {"id":0,"name":"Gate 0","faction":"pmc"},
        {"id":2,"name":"Gate 2","faction":"pmc"},
        {"id":3,"name":"Gate 3","faction":"pmc"},
        {"id":4,"name":"Cellars","faction":"pmc"}
    ]);
    let m = scan(
        &[
            "EXFIL01 Gate 8",
            "EXFIL02 Gate 0",
            "EXFIL03 Cellars",
            "EXFIL04 Gate 2",
        ],
        &gates,
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&m["exits"]), json!([[2, 0], [3, 4], [4, 2]]));
    assert_eq!(m["unmatched"][0]["why"], "name");
    assert_eq!(m["sure"], false);
    let zb = scan(
        &["EXFIL01 ZB-1O11", "EXFIL02 ZB-l013", "EXFIL03 Dorms V-Ex"],
        &customs(),
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&zb["exits"]), json!([[1, 11], [2, 10], [3, 14]]));
    assert_eq!(zb["sure"], true);
    let wrong = scan(
        &["EXFIL01 ZB-1013"],
        &json!([{"id":"a","name":"ZB-1011"}]),
        &Value::Null,
        "",
    );
    assert_eq!(wrong["unmatched"][0]["why"], "name");
}

#[test]
fn resolves_near_names_only_with_a_clear_margin() {
    let woods = json!([
        {"id":"s1","name":"UN Roadblock South","faction":"scav"},
        {"id":"s2","name":"UN Roadblock South","faction":"pmc"},
        {"id":"n","name":"UN Roadblock North","faction":"pmc"},
        {"id":"z","name":"ZB-014","faction":"pmc"},
        {"id":"out","name":"Outskirts","faction":"pmc"},
        {"id":"out2","name":"Outskirts","faction":"scav"}
    ]);
    let m = scan(
        &[
            "EXFIL01 UN Roadblock South",
            "EXFIL02 UN Roadblock North",
            "EXFIL03 ZB-014",
            "EXFIL04 Outskirts",
        ],
        &woods,
        &Value::Null,
        "",
    );
    assert_eq!(
        pairs(&m["exits"]),
        json!([[1, "s2"], [2, "n"], [3, "z"], [4, "out"]])
    );
    assert_eq!(m["sure"], true);
    let unclear = scan(
        &["EXFIL01 UN Roadblock Sorth", "EXFIL02 ZB-014"],
        &woods,
        &Value::Null,
        "",
    );
    assert_eq!(unclear["unmatched"][0]["why"], "ambiguous");
    assert_eq!(pairs(&unclear["exits"]), json!([[2, "z"]]));

    let lighthouse = json!([
        {"id":1,"name":"Southern Road","faction":"pmc"},
        {"id":2,"name":"Southern Road Landslide","faction":"scav"},
        {"id":3,"name":"Path to Shoreline","faction":"scav"},
        {"id":4,"name":"Path to Shoreline","faction":"pmc"},
        {"id":5,"name":"Mountain Pass","faction":"pmc"},
        {"id":6,"name":"Armored Train","faction":"shared"}
    ]);
    let scav = scan(
        &[
            "EXFIL01 Southern Road Landslide",
            "EXFIL02 Path to Shoreline",
            "EXFIL03 Armored Train 00:12:34",
        ],
        &lighthouse,
        &Value::Null,
        "",
    );
    assert_eq!(scav["faction"], "scav");
    assert_eq!(pairs(&scav["exits"]), json!([[1, 2], [2, 3], [3, 6]]));
    let pmc = scan(
        &["EXFIL01 Southern Road", "EXFIL02 Mountain Pass"],
        &lighthouse,
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&pmc["exits"]), json!([[1, 1], [2, 5]]));
}

#[test]
fn rejects_identical_names_and_reuse_of_an_exit_or_identifier() {
    let night = json!([
        {"id":"a","name":"Gate 3"}, {"id":"b","name":"Gate 3"}, {"id":"c","name":"Cellars"}
    ]);
    let m = scan(
        &["EXFIL01 Gate 3", "EXFIL02 Cellars"],
        &night,
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&m["exits"]), json!([[2, "c"]]));
    assert_eq!(m["unmatched"][0]["candidates"], json!(["a", "b"]));
    assert_eq!(m["sure"], false);
    let repeated = scan(
        &["EXFIL01 Emercom Checkpoint", "EXFIL02 Emercom Checkpoint"],
        &ground_zero(),
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&repeated["exits"]), json!([[1, "emer"]]));
    assert_eq!(repeated["sure"], false);
    let reused = json!([{"id":"a","name":"Bridge"},{"id":"a","name":"Hatch"}]);
    let duplicate = scan(
        &["EXFIL01 Bridge", "EXFIL02 Hatch"],
        &reused,
        &Value::Null,
        "",
    );
    assert_eq!(duplicate["sure"], false);
}

#[test]
fn requires_a_complete_ordered_sequence_for_each_kind() {
    let read = |lines: &[&str]| scan(lines, &ground_zero(), &streets(), "");
    let gap = read(&[
        "EXFIL01 Police Cordon V-Ex",
        "EXFIL03 Nakatani Basement Stairs",
    ]);
    assert_eq!(pairs(&gap["exits"]), json!([[1, "car"], [3, "stairs"]]));
    assert_eq!(gap["sure"], false);
    assert_eq!(
        read(&[
            "EXFIL02 Emercom Checkpoint",
            "EXFIL03 Nakatani Basement Stairs"
        ])["sure"],
        false
    );
    let unknown = read(&["EXFIL01 Police Cordon V-Ex", "EXFIL02 Some Unknown Place"]);
    assert_eq!(unknown["sure"], false);
    assert_eq!(unknown["unmatched"][0]["why"], "name");
    let order = read(&[
        "EXFIL01 Police Cordon V-Ex",
        "EXFIL03 Emercom Checkpoint",
        "EXFIL02 Nakatani Basement Stairs",
        "EXFIL04 Mira Ave",
    ]);
    assert_eq!(pairs(&order["exits"]), json!([[1, "car"], [4, "mira"]]));
    assert_eq!(order["sure"], false);
    assert_eq!(order["unmatched"][0]["n"], 2);
    for row in order["unmatched"].as_array().unwrap() {
        assert_eq!(row["why"], "order");
    }
    let reversed = read(&[
        "EXFIL05 Police Cordon V-Ex",
        "EXFIL06 Emercom Checkpoint",
        "EXFIL01 Nakatani Basement Stairs",
        "EXFIL02 Mira Ave",
    ]);
    assert_eq!(pairs(&reversed["exits"]), json!([[2, "mira"], [5, "car"]]));
    assert_eq!(reversed["sure"], false);
    let lost = read(&["EXFIL01 Police Cordon V-Ex", "EXFIL Emercom Checkpoint"]);
    assert_eq!(lost["unmatched"][0]["why"], "number");
    assert_eq!(lost["sure"], false);
    let one = read(&[
        "EXFIL01 Police Cordon V-Ex",
        "TRANSIT01 Transit to Streets of Tarkov",
    ]);
    assert_eq!(one["sure"], true);
    assert_eq!(one["transitsSure"], true);
    let gap = read(&[
        "EXFIL01 Police Cordon V-Ex",
        "TRANSIT02 Transit to Streets of Tarkov",
    ]);
    assert_eq!(gap["sure"], true);
    assert_eq!(gap["transitsSure"], false);
    let none = json!({"exits":[], "transits":[], "unmatched":[], "sure":false, "transitsSure":false, "faction":null});
    assert_eq!(read(&[]), none);
    assert_eq!(
        match_panel(&Value::Null, &Value::Null, &Value::Null, ""),
        none
    );
}

#[test]
fn rejects_mixed_sides_and_keeps_shared_only_lists_unassigned() {
    let exits = json!([
        {"id":"d","name":"Scav Dock","faction":"scav"}, {"id":"s","name":"Scav Hut","faction":"scav"},
        {"id":"b","name":"Bridge","faction":"pmc"}, {"id":"h","name":"Hatch","faction":"shared"}
    ]);
    let scav = scan(
        &["EXFIL01 Scav Dock", "EXFIL02 Scav Hut"],
        &exits,
        &Value::Null,
        "",
    );
    assert_eq!(scav["faction"], "scav");
    assert_eq!(scav["sure"], true);
    let mixed = scan(
        &["EXFIL01 Bridge", "EXFIL02 Scav Hut"],
        &exits,
        &Value::Null,
        "",
    );
    assert_eq!(pairs(&mixed["exits"]), json!([[1, "b"], [2, "s"]]));
    assert_eq!(mixed["sure"], false);
    assert_eq!(mixed["faction"], Value::Null);
    let shared = scan(&["EXFIL01 Hatch"], &exits, &Value::Null, "");
    assert_eq!(shared["sure"], true);
    assert_eq!(shared["faction"], Value::Null);
}

#[test]
fn deduplicates_a_shared_exit_only_at_the_same_position_and_floor() {
    let mut exits = json!([
        {"id":"alt", "name":"Sewer River", "faction":"shared", "x":-267.04,"y":-1.53,"z":219.48},
        {"id":"d", "name":"Sewer River", "faction":"pmc", "x":-267.04,"y":-1.53,"z":219.48}
    ]);
    let read = |c: &Value| scan(&["EXFIL01 Sewer River"], c, &Value::Null, "pmc");
    assert_eq!(pairs(&read(&exits)["exits"]), json!([[1, "d"]]));
    assert_eq!(read(&exits)["sure"], true);
    exits[0]["y"] = json!(-0.53);
    assert_eq!(read(&exits)["sure"], false);
}

// What Windows really reads from the game's own pictures (3840 x 2160): the
// slashed zero comes back as another letter and "UN" as "IJN" or "1-IN".
#[test]
fn reads_the_slashed_zero_and_tight_un_of_real_pictures() {
    let mut exits = ground_zero();
    let un = json!({"id":"un-car", "name":"UN Police Cordon V-Ex", "faction":"pmc"});
    exits.as_array_mut().unwrap().insert(0, un);
    let lines = [
        "Find an extraction point",
        "EXFIL\u{d8}I IJN Police Cordon V-Ex",
        "Not hostile to UN Force",
        "EXFIL\u{d8}2 Emercom Checkpoint",
        "EXFIL\u{d8}3 Nakatani Basement Stairs",
        "EXFIL\u{d8}4 Mira Ave (Flare)",
        "TRANSIT\u{d8}I Transit to Streets of Tarkov",
        "0: 18:44",
    ];
    assert!(looks_like_panel(&json!(lines)));
    let found = scan(&lines, &exits, &streets(), "pmc");
    let expected = json!([[1, "un-car"], [2, "emer"], [3, "stairs"], [4, "mira"]]);
    assert_eq!(pairs(&found["exits"]), expected);
    assert!(found["sure"] == true && found["transitsSure"] == true);

    let mut exits = customs();
    let un = json!({"id":"un-dorms", "name":"UN Dorms V-Ex", "faction":"pmc"});
    exits.as_array_mut().unwrap().push(un);
    let found = scan(
        &[
            "EXFIL\u{d8}I IJN Dorms V-Ex",
            "Not hostile to UN Force",
            "EXFIL\u{d8}2 ZB-1\u{d8}13",
            "EXFIL\u{d8}3 ZB-I\u{d8}II",
            "EXFIL\u{d8}4 1-IN Checkpoint",
            "Not hostile to UN Force",
            "EXFIL\u{d8}5 Trailer Park",
            "EXFIL\u{d8}6 Railroad to Reserve",
            "EXFIL\u{d8}7 Railroad Passage (Flare)",
        ],
        &exits,
        &json!([]),
        "pmc",
    );
    let names = found["exits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| &e["name"]);
    assert_eq!(
        names.collect::<Vec<_>>(),
        [
            "UN Dorms V-Ex",
            "ZB-1013",
            "ZB-1011",
            "UN Checkpoint",
            "Trailer Park",
            "Railroad to Reserve",
            "Railroad Passage (Flare)"
        ]
    );
    assert_eq!(found["sure"], true);
}
