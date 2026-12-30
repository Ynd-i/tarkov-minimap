use super::super::text::{read_tag, Kind};
use super::*;

fn rows(lines: &[&str]) -> Value {
    parse_panel(&json!(lines))["rows"].take()
}

fn numbers(lines: &[&str]) -> Value {
    Value::Array(
        rows(lines)
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["n"].clone())
            .collect(),
    )
}

#[test]
fn distinguishes_digit_damage_from_letter_damage() {
    use Kind::{Exfil, Transit};
    for (text, kind, n, clean) in [
        ("EXFIL01", Exfil, Some(1), true),
        ("EXFIL12", Exfil, Some(12), true),
        ("TRANSIT03", Transit, Some(3), true),
        ("EXFILO1", Exfil, Some(1), false),
        ("EXFIL0l", Exfil, Some(1), false),
        ("EXFlL01", Exfil, Some(1), true),
        ("EXF1L02", Exfil, Some(2), true),
        ("EXFI102", Exfil, Some(2), true),
        ("TRANS1T01", Transit, Some(1), true),
        ("TRAN5IT02", Transit, Some(2), true),
        ("EXFIL03:", Exfil, Some(3), true),
        ("EXFIL", Exfil, None, false),
        ("XFILOL", Exfil, None, false),
    ] {
        let tag = read_tag(text).unwrap();
        assert_eq!((tag.kind, tag.n, tag.clean), (kind, n, clean), "{text}");
    }
    for text in [
        "Exfil", "Transit", "EXIT01", "EXTRACT", "Police", "ZB-1011", "Gate", "30/30", "AK-74N",
        "12:34:56", "FILE01", "TRAINS", "EX",
    ] {
        assert!(read_tag(text).is_none(), "{text}");
    }
}

#[test]
fn reads_names_requirements_timers_and_transits() {
    let list = rows(&[
        "EXFIL01  Police Cordon V-Ex",
        "Requires a vehicle fee of 5000 roubles",
        "EXFIL02  Emercom Checkpoint     ??:??:??",
        "EXFIL03 Nakatani Basement Stairs",
        "EXFIL04 Mira Ave (Flare)",
        "TRANSIT01 Transit to Streets of Tarkov",
    ]);
    assert_eq!(
        list[0],
        json!({
            "kind":"exfil", "n":1, "name":"Police Cordon V-Ex",
            "extra":"Requires a vehicle fee of 5000 roubles", "status":"",
            "clean":true, "tag":"EXFIL01"
        })
    );
    assert_eq!(list[1]["status"], "??:??:??");
    assert_eq!(list[1]["extra"], "");
    assert_eq!(list[2]["name"], "Nakatani Basement Stairs");
    assert_eq!(list[3]["name"], "Mira Ave (Flare)");
    assert_eq!(list[4]["kind"], "transit");
    assert_eq!(list[4]["name"], "Transit to Streets of Tarkov");
    assert!(list.as_array().unwrap().iter().all(|r| r["clean"] == true));
}

#[test]
fn handles_split_tags_lookalikes_and_separate_names() {
    let lines = [
        "EXFILO1 Trailer Park",
        "EXFIL0Z ZB-1011",
        "EXFlL03 ZB-1013",
        "EX FIL 04 RUAF Roadblock",
        "EXF1L05 Old Gas Station",
        "EXFIL 06 Dorms V-Ex",
        "TRANS1T01 Transit to Reserve",
        "TRANSITO2 Transit to Factory",
    ];
    assert_eq!(numbers(&lines), json!([1, 2, 3, 4, 5, 6, 1, 2]));
    let list = rows(&lines);
    assert_eq!(list[3]["tag"], "EX FIL 04");
    assert_eq!(list[3]["name"], "RUAF Roadblock");
    assert_eq!(list[7]["settled"], "sequence");
    let list = rows(&[
        "ЕХFIL01",
        "Trailer Park",
        "EXFIL０２",
        "ZB-1011",
        "TRANSIT01",
        "Transit to Reserve",
    ]);
    assert_eq!(list[0]["name"], "Trailer Park");
    assert_eq!(list[1]["n"], 2);
    assert_eq!(list[1]["name"], "ZB-1011");
    assert_eq!(list[2]["name"], "Transit to Reserve");
}

#[test]
fn repairs_only_supported_numbers() {
    assert_eq!(
        numbers(&["EXFIL01 Gate 3", "EXFIL0l Gate 0", "EXFIL05 Cellars"]),
        json!([1, null, 5])
    );
    assert_eq!(
        numbers(&[
            "EXFIL01 Gate 3",
            "EXFIL02 Gate 0",
            "EXFIL Cellars",
            "EXFIL04 Med Tent Gate"
        ]),
        json!([1, 2, 3, 4])
    );
    let list = rows(&["EXFIL01 Gate 3", "EXFIL08 Gate 0", "EXFIL03 Cellars"]);
    assert_eq!(list[1]["n"], 2);
    assert_eq!(list[1]["settled"], "between");
    assert_eq!(
        numbers(&["EXFIL01 Gate 3", "EXFIL Gate 0"]),
        json!([1, null])
    );
    assert_eq!(numbers(&["EXFIL Gate 3", "EXFIL02 Gate 0"]), json!([1, 2]));
    let spaced = parse_panel(&json!([
        {"text":"EXFIL01 Gate 3", "x":100,"y":50,"w":150,"h":10},
        {"text":"EXFIL Gate 0", "x":100,"y":75,"w":150,"h":10},
        {"text":"EXFIL03 Cellars", "x":100,"y":300,"w":150,"h":10}
    ]));
    assert_eq!(spaced["rows"][1]["n"], Value::Null);
}

#[test]
fn reorders_boxed_fragments_and_ignores_unrelated_hud_text() {
    let line = |text: &str, x, y, w, h| json!({"text":text,"x":x,"y":y,"w":w,"h":h});
    let input = json!([
        line("13:07:42", 3600, 60, 120, 20),
        line("Police Cordon V-Ex", 2980, 260, 190, 20),
        line("EXFIL01", 2843, 261, 90, 20),
        line("Requires a vehicle fee of 5000 roubles", 2980, 285, 300, 16),
        line("EXFIL02", 2843, 310, 90, 20),
        line("Emercom Checkpoint", 2980, 309, 205, 20),
        line("??:??:??", 3420, 310, 80, 20),
        line("Quest objective updated", 2000, 311, 250, 20),
        line("EXFIL03 Nakatani Basement Stairs", 2843, 336, 400, 20),
        line("EXFIL04 Mira Ave (Flare)", 2843, 362, 300, 20),
        line("TRANSIT01 Transit to Streets of Tarkov", 2843, 388, 420, 20),
        line("Bear_Player42 was eliminated", 2150, 1124, 300, 20),
        line("AK-74N 30 / 30", 3100, 2000, 200, 20)
    ]);
    let list = &parse_panel(&input)["rows"];
    assert_eq!(list.as_array().unwrap().len(), 5);
    assert_eq!(list[0]["y"], 271);
    assert_eq!(list[0]["x"], 2843);
    assert_eq!(list[0]["name"], "Police Cordon V-Ex");
    assert_eq!(list[0]["extra"], "Requires a vehicle fee of 5000 roubles");
    assert_eq!(list[1]["name"], "Emercom Checkpoint");
    assert_eq!(list[1]["status"], "??:??:??");
    assert_eq!(list[4]["extra"], "");
}

#[test]
fn recognizes_status_column_from_word_boxes_and_falls_back_to_line_boxes() {
    let word = |text: &str, x, w| json!({"text":text,"x":x,"y":100,"w":w,"h":20});
    let mut line = word("EXFIL02 Armored Train", 100, 700);
    line["words"] = json!([
        word("EXFIL02", 100, 90),
        word("Armored", 230, 80),
        word("Train", 318, 50),
        word("00:12:34", 700, 90)
    ]);
    let list = parse_panel(&json!([{"text":"EXFIL01 D-2","x":100,"y":70,"w":200,"h":20},line]));
    assert_eq!(list["rows"][0]["name"], "D-2");
    assert_eq!(list["rows"][1]["name"], "Armored Train");
    assert_eq!(list["rows"][1]["status"], "00:12:34");
    line["words"][1]["h"] = 0.into();
    let fallback = parse_panel(&json!([line]));
    assert_eq!(fallback["rows"][0]["name"], "Armored Train");
    assert_eq!(fallback["rows"][0]["status"], "");
}

#[test]
fn strips_clocks_without_damaging_exit_numbers() {
    for (text, name) in [
        ("Armored Train 00:12:34", "Armored Train"),
        ("Emercom Checkpoint ??:??:??", "Emercom Checkpoint"),
        ("Emercom Checkpoint ? ?:? ?:? ?", "Emercom Checkpoint"),
        ("Emercom Checkpoint 77:77:77", "Emercom Checkpoint"),
        ("ZB-1011 00:04:59", "ZB-1011"),
        ("Gate 3", "Gate 3"),
        ("D-2", "D-2"),
        ("- Trailer Park .", "Trailer Park"),
    ] {
        assert_eq!(rows(&[&format!("EXFIL01 {text}")])[0]["name"], name);
    }
}

#[test]
fn requires_two_tags_and_rejects_non_panels() {
    for lines in [
        Value::Null,
        json!([]),
        json!(["13:07:42", "AK-74N 5.45x39 30 / 30", "Railway Exfil", "Transit to Woods", "N 15 30 NE 60", "", null, 42, {"text":""}]),
    ] {
        assert_eq!(parse_panel(&lines), json!({"rows":[]}));
        assert!(!looks_like_panel(&lines));
    }
    assert!(!looks_like_panel(&json!(["EXFIL01 Gate 3"])));
    assert!(looks_like_panel(&json!([
        "EXFIL01 Gate 3",
        "TRANSIT01 Transit to Woods"
    ])));
    assert!(looks_like_panel(&json!([
        "EXFILO1 Gate 3",
        "EXFlL02 Gate 0"
    ])));
}
