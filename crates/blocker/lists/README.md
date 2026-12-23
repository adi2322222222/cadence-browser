# Block lists

These two lists decide what Hedgewren blocks. They are data, not part of Hedgewren's own code, and they keep their own licence.

| File | List |
|---|---|
| `easylist.txt` | [EasyList](https://easylist.to), which blocks ads |
| `easyprivacy.txt` | [EasyPrivacy](https://easylist.to), which blocks trackers |

**Credit:** The EasyList authors (<https://easylist.to/>). The lists are available under the [GNU GPL 3 or later, or Creative Commons Attribution-ShareAlike 3.0 or later](https://easylist.to/pages/licence.html). Hedgewren uses them unchanged under Creative Commons Attribution-ShareAlike 3.0.

**Version:** the copies in [uBlockOrigin/uAssets at `3d6c505c9a79`](https://github.com/uBlockOrigin/uAssets/tree/3d6c505c9a7981c96ebd715d00957755725e2556/thirdparties/easylist), fetched on 22 December 2026.

To update them, replace both files with the copies from a newer commit, change the version above, and run `cargo test -p hedgewren-blocker`.
