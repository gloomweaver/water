/// The compiler to test: the one that `WATER_BIN` names, or the one that `bootstrap.sh` made.
pub fn water() -> String {
    let made = concat!(env!("CARGO_MANIFEST_DIR"), "/target/bootstrap/water");
    std::env::var("WATER_BIN").unwrap_or_else(|_| {
        assert!(std::path::Path::new(made).exists(), "run ./bootstrap.sh first");
        made.into()
    })
}
