//! Freehold: scripts in a file stay off until a person turns them on (FH-21). In its own test program,
//! because the setting is for the whole process.

use std::sync::Arc;

use pdfcraft_engine::{Edit, FieldValue, Session};
use pdfcraft_js::xfa_session::engines_started;

fn scripted_form() -> Arc<Vec<u8>> {
    Arc::new(pdfcraft_xfa::fixtures::shell(&pdfcraft_xfa::fixtures::scripted_template()))
}

fn session() -> Session {
    Session::new().with_clock(|| 1_700_000_000)
}

#[test]
fn scripts_stay_off_until_a_person_chooses() {
    // Upstream's default, for a program that doesn't say. Without this the checks below prove nothing.
    let mut on = session();
    assert!(on.javascript());
    let before = engines_started();
    on.open("on.pdf", None, scripted_form(), None).expect("opens");
    assert!(engines_started() > before, "this form runs a script when it opens");

    pdfcraft_engine::js::start_with_scripts_off();
    let mut off = session();
    assert!(!off.javascript(), "off from the start");
    let before = engines_started();
    let id = off.open("off.pdf", None, scripted_form(), None).expect("opens");
    assert!(off.get(id).unwrap().form.iter().any(|f| f.name.ends_with("qty")), "the form's fields are there");
    let qty = off.get(id).unwrap().form.iter().find(|f| f.name.ends_with("qty")).unwrap().name.clone();
    off.apply(id, Edit::SetFieldValue { name: qty.clone(), value: FieldValue::Text("7".into()) }).expect("a field can be filled");
    assert_eq!(off.get(id).unwrap().form.iter().find(|f| f.name == qty).unwrap().value, vec!["7".to_string()]);
    assert_eq!(engines_started(), before, "no script ran on open or on an edit");
    assert!(off.run_javascript(id, "1", None).is_err(), "nor when asked to");

    // A person's choice wins, either way.
    let mut chosen = session();
    chosen.set_javascript(true);
    assert!(chosen.javascript());
    let before = engines_started();
    chosen.open("chosen.pdf", None, scripted_form(), None).expect("opens");
    assert!(engines_started() > before, "scripts run once a person turns them on");
    chosen.set_javascript(false);
    assert!(!chosen.javascript());
}
