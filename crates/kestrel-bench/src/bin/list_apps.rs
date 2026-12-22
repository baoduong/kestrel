fn main() {
    let apps = kestrel_platform::apps::discover();
    println!("{} applications discovered", apps.len());
    for a in apps.iter().take(8) {
        println!("  {}  [{}]", a.name, a.bundle_id);
    }
}
