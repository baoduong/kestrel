use crate::manifest::Manifest;

#[must_use]
pub fn manifest_schema() -> schemars::Schema {
    schemars::schema_for!(Manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_published_schema_matches_the_current_manifest() {
        let published: serde_json::Value =
            serde_json::from_str(include_str!("../contracts/kestrel-extension.schema.json"))
                .unwrap();
        assert_eq!(&published, manifest_schema().as_value());
    }
}
