//! `src/publication.rs` is shared byte for byte with Supply-Chain-Cuts (`crates/supply/src/publication.rs`).
//! Both repositories pin the same hash; a change to either copy fails here until the pin and the
//! other copy are updated together.
use srl::data::sha256;

const PIN: &str = "71686d9d53e92015bc5e7bb5fd01fe9b792017784e8aa3ab33bbc9fa17bc8255";

// Publication matches the shared copy.
#[test]
fn published_copy() {
    let text = include_str!("../src/publication.rs").replace("\r\n", "\n");
    assert_eq!(sha256(text.as_bytes()), PIN);
}
