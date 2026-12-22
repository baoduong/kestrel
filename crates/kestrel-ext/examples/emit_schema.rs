use std::{fs, io, path::Path};

fn main() -> io::Result<()> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("contracts");
    fs::create_dir_all(&dir)?;
    let schema = serde_json::to_string_pretty(&kestrel_ext::schema::manifest_schema())?;
    fs::write(dir.join("kestrel-extension.schema.json"), schema + "\n")
}
