//! Finds the way to the rest of a list: the address of the next page, or the button that loads more.

use hedgewren_core::{Url, site};

use crate::Document;
use crate::tree::{Element, PAGE, Step};
use crate::words::{self, shows};

/// How "next" reads in the languages of most websites, in small letters.
const NEXT: [&str; 40] = [
    "avanti",
    "ileri",
    "następna",
    "næste",
    "nächste",
    "neste",
    "next",
    "nästa",
    "older",
    "older posts",
    "page suivante",
    "próxima",
    "próximo",
    "seguinte",
    "seuraava",
    "siguiente",
    "sonraki",
    "successiva",
    "successivo",
    "suivant",
    "suivante",
    "următoarea",
    "următorul",
    "volgende",
    "vor",
    "weiter",
    "další",
    "επόμενη",
    "вперед",
    "вперёд",
    "следующая",
    "下一页",
    "下一頁",
    "下一步",
    "次へ",
    "次のページ",
    "다음",
    "הבא",
    "التالي",
    "tiếp",
];
const SIGNS: &str = "›»→>≫⟩❯▶ ";
const MOST_IN_NAME: usize = 40;

/// How buttons that load more read, in small letters and without numbers. The first ones say it most
/// clearly.
const MORE: [&str; 58] = [
    "load more",
    "mehr laden",
    "weitere laden",
    "charger plus",
    "cargar más",
    "carregar mais",
    "carica altri",
    "carica altro",
    "meer laden",
    "încarcă mai mult",
    "załaduj więcej",
    "ladda fler",
    "last inn flere",
    "indlæs flere",
    "lataa lisää",
    "daha fazla yükle",
    "načíst další",
    "загрузить ещё",
    "загрузить еще",
    "加载更多",
    "載入更多",
    "さらに読み込む",
    "더 불러오기",
    "تحميل المزيد",
    "טען עוד",
    "tải thêm",
    "show more",
    "view more",
    "see more",
    "more results",
    "mehr anzeigen",
    "weitere anzeigen",
    "voir plus",
    "afficher plus",
    "ver más",
    "mostrar más",
    "ver mais",
    "mostrar mais",
    "mostra altri",
    "mostra altro",
    "vedi altro",
    "toon meer",
    "vezi mai mult",
    "afișează mai mult",
    "arată mai mult",
    "pokaż więcej",
    "visa fler",
    "vis flere",
    "näytä lisää",
    "daha fazla göster",
    "zobrazit další",
    "показать ещё",
    "показать еще",
    "查看更多",
    "もっと見る",
    "더 보기",
    "עוד",
    "xem thêm",
];

impl Document {
    /// The page after this one, if this is one of several.
    pub fn next_page(&self) -> Option<Url> {
        let mut by_word = None;
        let mut by_sign = None;
        let mut numbers: Vec<(usize, Url)> = Vec::new();
        let mut current = None;
        let mut walk = self.tree.walk(PAGE);
        while let Some(step) = walk.next() {
            let Step::In(id) = step else { continue };
            let Some(element) = self.tree.element(id) else { continue };
            if element.name() == "link" && element.has("rel", "next") {
                if let Some(address) = self.leads_on(element) {
                    return Some(address);
                }
                continue;
            }
            // The head of a page doesn't show, but what is above can be in it.
            if element.name() != "head" && !shows(element) {
                walk.leave_out(id);
                continue;
            }
            let name = || words::line(&self.tree, id, MOST_IN_NAME);
            let is_current = element.get("aria-current").is_some_and(|value| value != "false")
                || element.has("class", "current")
                || element.has("class", "active");
            if is_current && current.is_none() {
                current = name().trim().parse().ok();
            }
            if element.name() != "a" || is_off(element) {
                continue;
            }
            let Some(address) = self.leads_on(element) else { continue };
            if element.has("rel", "next") {
                return Some(address);
            }
            let name = name();
            if let Ok(number) = name.trim().parse::<usize>() {
                numbers.push((number, address));
                continue;
            }
            let label = element.get("aria-label").or(element.get("title")).unwrap_or_default();
            // Many links read "show more" and lead to something else. This one leads to more of the
            // same page.
            let is_more =
                || rank(&name).is_some() && address.path().starts_with(self.address.path());
            if is_next(&name) || is_next(label) || is_more() {
                by_word.get_or_insert(address);
            } else if !name.is_empty() && matches!(name.trim(), "›" | "»" | "→" | ">" | "≫" | "❯")
            {
                by_sign.get_or_insert(address);
            }
        }
        by_word.or(by_sign).or_else(|| by_number(&self.address, current, numbers))
    }

    /// The buttons that seem to load more of a list, the best one first. If the page is open in the
    /// engine, each has the number under which `reader.js` knows it.
    pub fn buttons_for_more(&self) -> Vec<Option<u32>> {
        let mut found = Vec::new();
        let mut walk = self.tree.walk(PAGE);
        while let Some(step) = walk.next() {
            let Step::In(id) = step else { continue };
            let Some(element) = self.tree.element(id) else { continue };
            // A field has no text to show, but it can be a button.
            if !shows(element) && element.name() != "input" {
                walk.leave_out(id);
                continue;
            }
            // A link that leads somewhere is no button.
            let is_button = match element.name() {
                "button" => true,
                "input" => element.has("type", "button") || element.has("type", "submit"),
                "a" => element.get("href").is_none_or(|href| {
                    href.trim().starts_with('#') || href.trim().starts_with("javascript:")
                }),
                _ => element.has("role", "button"),
            };
            if !is_button || is_off(element) {
                continue;
            }
            walk.leave_out(id);
            let name = words::line(&self.tree, id, MOST_IN_NAME);
            let names = [Some(name.as_str()), element.get("aria-label"), element.get("value")];
            let rank = names.into_iter().flatten().filter_map(rank).min();
            if let Some(rank) = rank {
                let number = element.get("data-button").and_then(|number| number.parse().ok());
                found.push((rank, number));
            }
        }
        // A list ends with its button, so the last of several is the most likely one.
        found.reverse();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, number)| number).collect()
    }

    /// Where a link leads, if that is another page of this website.
    fn leads_on(&self, element: &Element) -> Option<Url> {
        let mut address = self.join(element.get("href")?)?;
        address.set_fragment(None);
        let mut here = self.address.clone();
        here.set_fragment(None);
        (address != here && site(&address) == site(&here)).then_some(address)
    }
}

/// Whether nobody can press a link.
fn is_off(element: &Element) -> bool {
    element.has("class", "disabled")
        || element.get("disabled").is_some()
        || element.get("aria-disabled").is_some_and(|value| value == "true")
}

fn is_next(name: &str) -> bool {
    let name = name.to_lowercase();
    let name = name.trim_matches(|letter: char| SIGNS.contains(letter) || letter.is_whitespace());
    let name = name.strip_suffix(" page").or(name.strip_suffix(" seite")).unwrap_or(name);
    let name = name.strip_suffix(" página").or(name.strip_suffix(" pagina")).unwrap_or(name);
    NEXT.contains(&name)
}

/// How clearly the name of a button says that it loads more of a list. The lower, the clearer.
fn rank(name: &str) -> Option<usize> {
    if name.chars().count() > MOST_IN_NAME {
        return None;
    }
    // Such as "Show 24 more results (124)".
    let name = name.to_lowercase();
    let name = name.replace(|letter: char| !letter.is_alphabetic(), " ");
    let name = format!(" {} ", name.split_whitespace().collect::<Vec<_>>().join(" "));
    let is_there = |words: &&str| {
        // Some languages write no spaces between words.
        if words.is_ascii() { name.contains(&format!(" {words} ")) } else { name.contains(*words) }
    };
    let clear = MORE.iter().position(is_there);
    let others = [" more ", " mehr ", " plus ", " más ", " mais ", " altro ", " meer "];
    clear
        .or_else(|| others.contains(&name.as_str()).then_some(MORE.len()))
        .or_else(|| is_next(&name).then_some(MORE.len() + 1))
}

/// Some pages only have links with numbers. The next one has a number one higher than this page, and
/// its address looks like the others.
fn by_number(here: &Url, current: Option<usize>, numbers: Vec<(usize, Url)>) -> Option<Url> {
    // A list that begins has a link to its second page, and some numbers are no pages at all.
    let is_page = |(number, address): &&(usize, Url)| {
        address.as_str().contains(&number.to_string()) && address.host_str() == here.host_str()
    };
    let pages: Vec<_> = numbers.iter().filter(is_page).collect();
    // Without a sign for the current one, it is the number that has no link.
    let current = current.or_else(|| {
        let has = |wanted: usize| pages.iter().any(|(number, _)| *number == wanted);
        (1..=pages.len() + 1).find(|number| !has(*number))
    })?;
    if pages.len() < 2 && current != 1 {
        return None;
    }
    pages.iter().find(|(number, _)| *number == current + 1).map(|(_, address)| address.clone())
}
