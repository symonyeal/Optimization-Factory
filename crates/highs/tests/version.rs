//! The linked HiGHS is the release highs-sys 1.16.1 bundles. With `discover`, highs-sys accepts any HiGHS from
//! 1.5.0 that pkg-config finds, and another release could change the results; this test refuses it.

#[test]
fn linked_version() {
    // SAFETY: the version functions take no arguments and read constants.
    let v =
        unsafe { (highs_sys::Highs_versionMajor(), highs_sys::Highs_versionMinor(), highs_sys::Highs_versionPatch()) };
    assert_eq!(v, (1, 16, 1), "linked HiGHS is not 1.16.1; rebuild the prebuilt HiGHS or unset PKG_CONFIG_PATH");
}
