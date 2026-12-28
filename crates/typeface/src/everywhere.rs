//! The fonts that a website may use.
//!
//! Many programs bring fonts along, and people add their own. A website can try out names and
//! recognise a computer by the fonts it finds. On Windows, nothing tells computers apart as well as
//! this ([a study with 25 million people](https://fingerprinting.study/)). So a website only finds
//! the fonts that every Windows has, and the ones that it brings along itself.

/// The families that Windows 10 and Windows 11 both install, in every language. Microsoft lists them
/// for [10](https://learn.microsoft.com/typography/fonts/windows_10_font_list) and
/// [11](https://learn.microsoft.com/typography/fonts/windows_11_font_list). What only one of them
/// has is missing here, such as `Segoe UI Variable`, because it would tell which one it is.
const FAMILIES: [&str; 71] = [
    "Arial",
    "Arial Black",
    "Bahnschrift",
    "Calibri",
    "Calibri Light",
    "Cambria",
    "Cambria Math",
    "Candara",
    "Candara Light",
    "Comic Sans MS",
    "Consolas",
    "Constantia",
    "Corbel",
    "Corbel Light",
    "Courier New",
    "Ebrima",
    "Franklin Gothic",
    "Franklin Gothic Medium",
    "Gabriola",
    "Gadugi",
    "Georgia",
    "HoloLens MDL2 Assets",
    "Impact",
    "Ink Free",
    "Javanese Text",
    "Leelawadee UI",
    "Lucida Console",
    "Lucida Sans Unicode",
    "Malgun Gothic",
    "Marlett",
    "Microsoft Himalaya",
    "Microsoft JhengHei",
    "Microsoft JhengHei UI",
    "Microsoft New Tai Lue",
    "Microsoft PhagsPa",
    "Microsoft Sans Serif",
    "Microsoft Tai Le",
    "Microsoft YaHei",
    "Microsoft YaHei UI",
    "Microsoft Yi Baiti",
    "MingLiU-ExtB",
    "MingLiU_HKSCS-ExtB",
    "Mongolian Baiti",
    "MS Gothic",
    "MS PGothic",
    "MS UI Gothic",
    "MV Boli",
    "Myanmar Text",
    "Nirmala UI",
    "NSimSun",
    "Palatino Linotype",
    "PMingLiU-ExtB",
    "Segoe MDL2 Assets",
    "Segoe Print",
    "Segoe Script",
    "Segoe UI",
    "Segoe UI Emoji",
    "Segoe UI Historic",
    "Segoe UI Symbol",
    "SimSun",
    "SimSun-ExtB",
    "Sylfaen",
    "Symbol",
    "Tahoma",
    "Times New Roman",
    "Trebuchet MS",
    "Verdana",
    "Webdings",
    "Wingdings",
    "Yu Gothic",
    "Yu Gothic UI",
];

/// How the names of files begin that Microsoft Office adds to `Arial` and `Franklin Gothic`.
const ADDED: [&str; 5] = ["arialn", "frab", "frad", "frah", "framdcn"];

/// Whether every Windows has this family.
pub fn is_everywhere(family: &str) -> bool {
    FAMILIES.iter().any(|other| other.eq_ignore_ascii_case(family))
}

/// Whether another program added this file to a family that every Windows has.
pub fn is_added(file: &str) -> bool {
    let file = file.to_ascii_lowercase();
    ADDED.iter().any(|start| file.starts_with(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_every_windows_has_is_there() {
        for family in ["Arial", "arial", "Segoe UI Emoji", "TIMES NEW ROMAN", "Yu Gothic"] {
            assert!(is_everywhere(family), "{family}");
        }
        for family in ["Segoe UI Variable", "Fira Code", "Arial Narrow", "Meiryo", "Ari", ""] {
            assert!(!is_everywhere(family), "{family}");
        }
    }

    #[test]
    fn an_office_program_adds_nothing() {
        for file in ["ARIALN.TTF", "arialnbi.ttf", "FRABK.TTF", "FRADMCN.TTF", "FRAMDCN.TTF"] {
            assert!(is_added(file), "{file}");
        }
        for file in ["arial.ttf", "ARIALBD.TTF", "ariblk.ttf", "framd.ttf", "framdit.ttf"] {
            assert!(!is_added(file), "{file}");
        }
    }

    #[test]
    fn no_family_is_there_twice() {
        let mut families = FAMILIES.map(str::to_ascii_lowercase).to_vec();
        families.sort_unstable();
        families.dedup();
        assert_eq!(families.len(), FAMILIES.len());
    }
}
