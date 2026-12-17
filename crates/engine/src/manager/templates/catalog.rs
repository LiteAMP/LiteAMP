//! Verified offline defaults. Publisher checks can add releases at runtime.
//! Keep each CMS newest first and verify the full installation before
//! updating these fallback SHA-256 pins.
use super::*;
use std::sync::LazyLock;

pub(super) static BUILTINS: LazyLock<Vec<Template>> = LazyLock::new(|| {
    let pin = |id, version: &str, size, checksum: &str, min_php: &str| {
        Template::from_release(
            id,
            Release {
                version: version.into(),
                size,
                checksum: checksum.into(),
                min_php: min_php.into(),
            },
        )
    };
    vec![
        pin(
            Wordpress,
            "7.2",
            44133768,
            "1c2cc8b25bf47aedc0bf5efcdd3188280cadab326ef40f2f90f84940517889a7",
            "7.4.4",
        ),
        pin(
            Wordpress,
            "7.1.5",
            37245999,
            "cd44160a3fcce179fe170331132fcfc05e84e2f9284e2aad38df2aea6edaeab1",
            "7.4.4",
        ),
        pin(
            Wordpress,
            "7.0.9",
            31438844,
            "5a46f3c0443a321afa1f511ec3007fc636fdbd2e7598871020351edeffa1e1a0",
            "7.4.4",
        ),
        pin(
            Wordpress,
            "6.9.12",
            28690530,
            "35d12b6e9b82bd71f7b34b5e64e029daff5c91936a5969cd0b3214df470bfb0a",
            "7.4.4",
        ),
        pin(
            Joomla,
            "6.2.2",
            35460815,
            "1866010a481cd5c089ab14c839849dcc345427343f0b372ad402a92a23ef6263",
            "8.3",
        ),
        pin(
            Joomla,
            "6.1.4",
            35555274,
            "817d2fa37c7f8a7ecbd1d028d6be9362dc6e5fd693f9e07e7fdb9998431e7196",
            "8.3",
        ),
        pin(
            Joomla,
            "6.0.4",
            33116368,
            "3f5d8ef731fa068c5f08518892c5751432c48d1ff307f01c746db7fd8bc25b8a",
            "8.3",
        ),
        pin(
            Joomla,
            "5.4.12",
            34923720,
            "d810c9f98449517d0cd6ffc377fe844a63951fdeea3204686e3430cec3968432",
            "8.1",
        ),
        pin(
            Joomla,
            "3.10.12",
            14039352,
            "f1d070e1057abd16d31c2e0417119a0a6612d24ea290824cb1f1c392176f383e",
            "7.4.4",
        ),
        pin(Php, "", 0, "", ""),
    ]
});
