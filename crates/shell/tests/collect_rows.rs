//! `collect_rows`: products, search results and tables as rows, from several pages.
//!
//! As in `agent.rs`, nothing is tested without a screen.

mod common;

use std::fs;
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use common::agent::{Agent, TIME_LIMIT, agent};
use common::{Site, answer, page, path};
use serde_json::{Value, json};

/// How many products each shop has, and how many are in one page. So the last page has only one.
const PRODUCTS: usize = 57;
const IN_PAGE: usize = 8;
const PAGES: usize = 8;

fn name(product: usize) -> String {
    match product % 7 {
        0 => format!("Owl {product}, \"grey\""),
        1 => format!("Käuzchen {product} & friends"),
        _ => format!("Owl {product}"),
    }
}

fn price(product: usize) -> String {
    format!("€{}.{:02}", product * 3, product)
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;")
}

/// The products in a page, counted from 1.
fn products(page: usize) -> impl Iterator<Item = usize> {
    let first = (page - 1) * IN_PAGE + 1;
    first..(first + IN_PAGE).min(PRODUCTS + 1)
}

/// The number of the page in an address such as `/table?page=2`.
fn number(path: &str) -> usize {
    path.split_once('=').map_or(1, |(_, number)| number.parse().unwrap())
}

/// What is around the products in every shop.
fn shop(inside: &str) -> String {
    page(&format!(
        "<!doctype html><title>Shop</title><header><nav><ul><li><a href=/>Start</a><li><a \
         href=/help>Help and questions</a><li><a href=/basket>Basket</a></ul></nav></header>\
         <main><h1>All our owls</h1>{inside}</main><footer><ul><li><a href=/about>About us and our \
         owls</a><li><a href=/terms>Terms</a><li><a href=/jobs>Jobs</a></ul></footer>"
    ))
}

/// A table in which some cells belong to several rows.
fn table(path: &str) -> String {
    let page = number(path);
    let rows: String = products(page)
        .enumerate()
        .map(|(place, product)| {
            let kind = if place % 4 == 0 { "<td rowspan=4>Wood" } else { "" };
            let (name, price) = (escaped(&name(product)), price(product));
            format!("<tr>{kind}<td><a href='/owl/{product}'>{name}</a><td>{price}")
        })
        .collect();
    let next = match page {
        PAGES => String::new(),
        _ => format!("<a rel=next href='/table?page={}'>Go on</a>", page + 1),
    };
    shop(&format!("<table><thead><tr><th>Kind<th>Title<th>Price<tbody>{rows}</table>{next}"))
}

/// Cards in a grid with three columns. Some cost less today, and an ad stands between them.
fn cards(path: &str) -> String {
    let page = number(path);
    let card = |product: &usize| {
        let is_sale = product.is_multiple_of(5);
        let badge = if is_sale { "<span class=badge>Sale</span>" } else { "" };
        let old = if is_sale { "<del class=product-card__old>€999</del> " } else { "" };
        let (name, price) = (escaped(&name(*product)), price(*product));
        format!(
            "<div class='product-card product-{product}'><a href='/owl/{product}'><img \
             data-src='/{product}.jpg' src='data:image/gif;base64,R0lGODlhAQABAAAAACw='></a>{badge}\
             <h2 class=product-card__title><a href='/owl/{product}'>{name}</a></h2>{old}<span \
             class=product-card__price>{price}</span><button>Add to basket</button></div>"
        )
    };
    let all: Vec<_> = products(page).collect();
    let rows = all
        .chunks(3)
        .map(|row| format!("<div class=row>{}</div>", row.iter().map(card).collect::<String>()));
    let rows: Vec<_> = rows.collect();
    let next = match page {
        PAGES => "<li class=disabled>›".to_owned(),
        _ => format!("<li><a href='/cards?page={}'>›</a>", page + 1),
    };
    let ad = "<div class=row><div class=ad><p>Our letter comes every week</p></div></div>";
    shop(&format!("<div class=grid>{}</div><ul class=pages><li>‹{next}</ul>", rows.join(ad)))
}

/// Only titles and texts, one after the other, and the pages have only numbers.
fn plain(path: &str) -> String {
    let page = number(path);
    let owls: String = products(page)
        .map(|product| {
            let (name, price) = (escaped(&name(product)), price(product));
            format!("<h3><a href='/owl/{product}'>{name}</a></h3><p>{price}</p><p>In stock</p>")
        })
        .collect();
    let numbers = (1..=PAGES).map(|other| match other {
        _ if other == page => format!("<b>{other}</b> "),
        _ => format!("<a href='/plain?page={other}'>{other}</a> "),
    });
    shop(&format!("{owls}<div>{}</div>", numbers.collect::<String>()))
}

/// Products as data, for scripts.
fn data(path: &str) -> String {
    let all = products(number(path)).filter(|product| *product <= PRODUCTS);
    let all =
        all.map(|product| json!({ "id": product, "name": name(product), "price": price(product) }));
    answer(&["Content-Type: application/json"], &Value::Array(all.collect()).to_string())
}

/// How scripts add products to a page.
const ADD: &str = "
    let page = 0, isBusy = false;
    const make = (tag, name, inner) => {
        const element = document.createElement(tag);
        if (name) element.className = name;
        element.append(...inner);
        return element;
    };
    const add = async list => {
        if (isBusy) return;
        isBusy = true;
        const answer = await fetch(`/data?page=${page + 1}`);
        const all = await answer.json();
        page += 1;
        for (const { id, name, price } of all) {
            const link = make('a', '', [make('div', 'css-1x9 e7', [name])]);
            link.href = `/owl/${id}`;
            list.append(make('div', 'css-8a2 k3', [link, make('div', 'css-77q', [price])]));
        }
        isBusy = false;
        return all.length === 8;
    };";

/// Everything comes from scripts, and more of it after a click.
fn button() -> String {
    shop(&format!(
        "<p>Owls: <button>Show more filters</button></p><div id=list></div>
         <button id=more>Load more</button><script>{ADD}
         const go = async () => {{ if (!await add(list)) more.remove(); }};
         more.onclick = go; go();</script>"
    ))
}

/// The first products are in the file, and the others come when someone scrolls to the end.
fn endless() -> String {
    let first: String = products(1)
        .map(|product| {
            format!(
                "<div class='css-8a2 k3'><a href='/owl/{product}'><div class='css-1x9 \
                 e7'>{}</div></a><div class=css-77q>{}</div></div>",
                escaped(&name(product)),
                price(product)
            )
        })
        .collect();
    shop(&format!(
        "<style>#list > div {{ height: 300px }}</style><p>{}</p><div id=list>{first}</div>\
         <script>{ADD} page = 1; let isDone = false;
         addEventListener('scroll', async () => {{
             const left = document.documentElement.scrollHeight - innerHeight - scrollY;
             if (left < 100 && !isDone) isDone = !await add(list);
         }});</script>",
        "All of them hatched here in spring and love the night. ".repeat(6)
    ))
}

fn shops() -> Site {
    Site::answering(|request| {
        let path = path(request);
        match path.split('?').next().unwrap() {
            "/table" => table(path),
            "/cards" => cards(path),
            "/plain" => plain(path),
            "/data" => data(path),
            "/button" => button(),
            "/endless" => endless(),
            "/two" => two(),
            "/broken" if number(path) < 3 => table(path).replace("/table?", "/broken?"),
            "/broken" => {
                "HTTP/1.1 500 Oops\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            }
            "/closed" => table(path).replace("/table?page=2", "/secret?page=2"),
            "/robots.txt" => {
                answer(&["Content-Type: text/plain"], "User-agent: *\nDisallow: /secret")
            }
            "/sends" => sends(),
            _ => answer(&["Content-Type: text/plain"], ""),
        }
    })
}

/// Two lists in one page, and a menu.
fn two() -> String {
    let owls = (1..=30).map(|owl| {
        format!("<li><h3><a href='/owl/{owl}'>{}</a></h3><p>{} g</p>", name(owl), owl * 100)
    });
    let news = (1..=4).map(|news| format!("<div><time>{news} May</time><p>News {news}</p></div>"));
    shop(&format!(
        "<ul>{}</ul><h2>What is new</h2><section>{}</section>",
        owls.collect::<String>(),
        news.collect::<String>()
    ))
}

/// The button sends something away.
fn sends() -> String {
    shop(&format!(
        "<div id=list></div><form method=post action=/order><button>Load more</button></form>\
         <script>{ADD} add(list);</script>"
    ))
}

/// The text of the answer, which has to say that it worked.
fn collect(agent: &mut Agent, arguments: Value) -> String {
    let reply = agent.call("collect_rows", arguments);
    assert!(!reply.failed, "{}", reply.text);
    reply.text
}

/// The file with all rows that an answer names.
fn file(text: &str) -> PathBuf {
    let line = text.lines().find_map(|line| line.split_once("done with Hedgewren: "));
    PathBuf::from(line.unwrap_or_else(|| panic!("no file in {text}")).1)
}

/// Reads the rows of a file as `collect_rows` writes them.
fn read(file: &str) -> Vec<Vec<String>> {
    let (mut rows, mut is_quoted) = (vec![vec![String::new()]], false);
    for letter in file.chars() {
        let row = rows.last_mut().unwrap();
        match letter {
            // Two quotation marks are one, and then this is quoted again.
            '"' if !is_quoted && row.last().unwrap().ends_with('\0') => {
                row.last_mut().unwrap().pop();
                row.last_mut().unwrap().push('"');
                is_quoted = true;
            }
            '"' if is_quoted => {
                is_quoted = false;
                row.last_mut().unwrap().push('\0');
            }
            '"' => is_quoted = true,
            ',' if !is_quoted => row.push(String::new()),
            '\n' if !is_quoted => rows.push(vec![String::new()]),
            letter => row.last_mut().unwrap().push(letter),
        }
    }
    rows.pop();
    let plain = |row: Vec<String>| row.into_iter().map(|cell| cell.replace('\0', "")).collect();
    rows.into_iter().map(plain).collect()
}

/// Checks that every product is there, in the right order, with the right price and address.
fn check(rows: &[Vec<String>], site: &Site) {
    let place = |name: &str| {
        let place = rows[0].iter().position(|column| column == name);
        place.unwrap_or_else(|| panic!("no {name} in {:?}", rows[0]))
    };
    let [title, cost, link] = ["title", "price", "link"].map(place);
    for (row, product) in rows[1..].iter().zip(1..) {
        assert_eq!(row[title], name(product), "{row:?}");
        assert_eq!(row[cost], price(product), "{row:?}");
        assert_eq!(row[link], format!("{}owl/{product}", site.address()), "{row:?}");
    }
    assert_eq!(rows.len() - 1, PRODUCTS);
}

#[test]
fn five_different_shops_come_as_complete_rows() {
    let site = shops();
    let mut agent = agent!(&json!({}), None);
    for shop in ["table", "cards", "plain", "button", "endless"] {
        let start = Instant::now();
        let address = format!("{}{shop}", site.address());
        let text = collect(&mut agent, json!({ "address": address, "pages": 20 }));
        println!("{shop} took {:?}", start.elapsed());
        assert!(text.contains("Title: Shop\nList 1"), "{text}");
        let count = format!("All {PRODUCTS} rows, from {PAGES} pages.\n");
        assert!(text.contains(&count), "{shop}: {text}");
        assert!(text.contains("The list ends there."), "{shop}: {text}");
        assert!(!text.contains("ended early") && !text.contains("goes on"), "{text}");
        let rows = fs::read_to_string(file(&text)).unwrap();
        println!("{}", rows.lines().take(8).collect::<Vec<_>>().join("\n"));
        let mut rows = read(&rows);
        if shop == "table" {
            // The table calls it like this itself.
            assert_eq!(rows[0][..3], ["Kind", "Title", "Price"]);
            assert!(rows[1..].iter().all(|row| row[0] == "Wood"));
            rows[0] = rows[0].iter().map(|column| column.to_lowercase()).collect();
        }
        if shop == "cards" {
            let place = |name: &str| rows[0].iter().position(|column| column == name).unwrap();
            let (old, picture) = (place("old price"), place("picture"));
            assert_eq!((rows[4][old].as_str(), rows[5][old].as_str()), ("", "€999"));
            assert_eq!(rows[5][picture], format!("{}5.jpg", site.address()));
        }
        check(&rows, &site);
    }
    // Those that need no scripts never opened, so nobody asked for their pictures.
    assert!(!site.all_paths().iter().any(|path| path.ends_with(".jpg")));
}

#[test]
fn an_agent_chooses_the_list_the_columns_and_the_rows() {
    let site = shops();
    let mut agent = agent!(&json!({}), None);
    let address = format!("{}two", site.address());
    let text = collect(&mut agent, json!({ "address": address }));
    assert!(text.contains("List 1 \"All our owls\", 30 rows: title, text, link\n"), "{text}");
    assert!(
        text.contains("Also in this page:\nList 2 \"What is new\", 4 rows: date, title"),
        "{text}"
    );
    assert!(text.contains("Owl 20 | 2000 g") && text.contains("All 30 rows"), "{text}");

    // A part of them comes without asking the website again.
    let _ = site.all_paths();
    let text = collect(&mut agent, json!({ "address": address, "from_row": 21 }));
    assert!(text.contains("title | text | link\nOwl 21, \"grey\" | 2100 g"), "{text}");
    let end = "Rows 21 to 30 of 30, from one page.\nThe list ends there.";
    assert!(text.ends_with(end), "{text}");
    assert!(site.all_paths().is_empty());

    let fields = json!({ "address": address, "fields": ["Text", "title"], "format": "json" });
    let text = collect(&mut agent, fields);
    assert!(text.contains("{\"text\": \"200 g\", \"title\": \"Owl 2\"}"), "{text}");
    let rows: Value = serde_json::from_slice(&fs::read(file(&text)).unwrap()).unwrap();
    assert_eq!((rows.as_array().unwrap().len(), &rows[29]["text"]), (30, &json!("3000 g")));
    for list in [json!(2), json!("what is"), json!("news 3")] {
        let text = collect(&mut agent, json!({ "address": address, "list": list }));
        assert!(text.contains("List 2 \"What is new\", 4 rows"), "{text}");
        assert!(text.contains("3 May | News 3\n") && text.contains("All 4 rows"), "{text}");
        assert!(!text.contains(".csv"), "{text}");
    }

    for (arguments, expected) in [
        (json!({ "address": address, "list": 7 }), "List 2 \"What is new\", 4 rows"),
        (json!({ "address": address, "fields": ["colour"] }), "no column colour"),
        (json!({ "address": format!("{}owl", site.address()) }), "Use read_pages"),
        (json!({}), "either address"),
    ] {
        let reply = agent.call("collect_rows", arguments);
        assert!(reply.failed && reply.text.contains(expected), "{}", reply.text);
    }
}

#[test]
fn rows_stay_if_a_later_page_fails() {
    let site = shops();
    let mut agent = agent!(&json!({}), None);
    let at = |path: &str| format!("{}{path}", site.address());
    let text = collect(&mut agent, json!({ "address": at("broken"), "pages": 5 }));
    assert!(text.contains(&format!("Next page: {}\n", at("broken?page=3"))), "{text}");
    assert!(
        text.contains("All 16 rows, from 2 pages.\nIt ended early. The website answered"),
        "{text}"
    );
    let text = collect(&mut agent, json!({ "address": at("closed"), "pages": 5 }));
    assert!(
        text.contains("All 8 rows, from one page.\nIt ended early. Its website asks"),
        "{text}"
    );
    assert!(!site.paths().iter().any(|path| path.starts_with("/secret")));
    // One page is enough if the agent doesn't ask for more, and then it learns how to go on.
    let text = collect(&mut agent, json!({ "address": at("cards") }));
    assert!(text.contains(&format!("Next page: {}\n", at("cards?page=2"))), "{text}");
    assert!(text.contains("The list goes on."), "{text}");
    let text = collect(&mut agent, json!({ "address": at("button") }));
    assert!(text.contains("All 8 rows") && text.contains("seems to have more"), "{text}");
}

#[test]
fn an_open_page_loads_more_only_if_agents_may_click() {
    let site = shops();
    let address = |path: &str| format!("{}{path}", site.address());
    for acts in [true, false] {
        let mut agent = agent!(&json!({ "acts": acts }), Some(&address("table")));
        let tab = agent.call("read_open_page", json!({})).tab();
        let text = collect(&mut agent, json!({ "tab": tab, "pages": 20 }));
        assert!(text.contains(&format!("{PRODUCTS} rows, from {PAGES} pages.")), "{text}");
        // The person sees where it is now.
        let page = agent.call("read_page", json!({ "tab": tab }));
        assert!(page.text.contains(&address("table?page=8")), "{}", page.text);

        let open = json!({ "address": address("button"), "clean": true });
        let tab = agent.call("open_page", open).tab();
        let text = collect(&mut agent, json!({ "tab": tab, "pages": 3 }));
        let count = if acts { "All 24 rows, from 3 pages." } else { "All 8 rows, from one page." };
        assert!(text.contains(count), "{text}");

        // Nobody orders something by collecting rows.
        let _ = site.all_paths();
        let text = collect(&mut agent, json!({ "address": address("sends"), "pages": 3 }));
        assert!(text.contains("All 8 rows, from one page."), "{text}");
        assert!(!site.paths().iter().any(|path| path == "/order"));
    }
}

#[test]
fn files_go_when_the_agent_leaves() {
    let site = shops();
    for keeps_files in [false, true] {
        let mut agent = agent!(&json!({ "keeps_files": keeps_files }), None);
        let address = format!("{}two", site.address());
        let file = file(&collect(&mut agent, json!({ "address": address })));
        assert!(file.starts_with(agent.folder.path().join("agent-files")) && file.exists());
        drop(agent.input.take());
        let start = Instant::now();
        let time = if keeps_files { Duration::from_secs(2) } else { TIME_LIMIT };
        while file.exists() && start.elapsed() < time {
            thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(file.exists(), keeps_files);
    }
}
