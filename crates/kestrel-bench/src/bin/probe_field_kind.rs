//! What does the classifier say about the application in front right now?
//!
//! Expansion is declined in any field FR-029 does not guarantee, and when
//! that happens the owner's question is "why not here?". This answers it in
//! one shot: which application is in front, how its focused field is
//! classified, and where the walk stopped if the answer is `Unknown`.
//!
//! It is also how the terminal data point of spike S-04 is measured. Running
//! this from a shell leaves the terminal frontmost, so the classifier is
//! inspecting a different process — which is the case it is built for, and
//! the case a probe cannot create by inspecting itself.
//!
//! Reads only. Nothing is typed, focused, moved or changed.

use kestrel_platform::{focus, insertion, permissions};

fn main() {
    let frontmost = focus::frontmost_bundle_id();
    let kind = focus::focused_field();
    let why = focus::diagnose();

    println!("Frontmost application");
    println!("  {}\n", frontmost.as_deref().unwrap_or("(none reported)"));

    println!("Accessibility");
    println!("  claimed   {}", permissions::is_trusted());
    println!("  answers   {}\n", focus::accessibility_works());

    println!("Focused field");
    println!("  classified  {kind:?}");
    println!("  walk        {why:?}");
    println!("  secure      {}\n", insertion::secure_input_active());

    let verdict = match kind {
        focus::FieldKind::Standard => {
            "Expansion WOULD run here: this is a field the system draws, which \
             is the only case FR-029 guarantees."
        }
        focus::FieldKind::NonStandard => {
            "Expansion is DECLINED here. The application draws its own text \
             field, so a keyword could be replaced in the wrong place or not \
             at all. Declining is the designed behaviour, not a failure."
        }
        focus::FieldKind::Unknown => {
            "Expansion is DECLINED here, because nothing could be established. \
             The walk above says where it stopped: no focused element usually \
             means nothing has focus, or the application refused to answer."
        }
    };
    println!("{verdict}");
}
