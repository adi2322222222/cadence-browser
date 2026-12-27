//! What the shield does to a page: ads go, their places close, and pages that look for a blocker find
//! nothing.
//!
//! The names of the trackers in here are real, but no request leaves this computer.

mod common;

use std::collections::HashMap;

use common::{Site, answer, header, hedgewren, lead_here, page, path, run, stdout};

/// A page with ads, which tells its website what it sees.
const PAGE: &str = "<!DOCTYPE html><title>news</title>
    <ins id=ad class=adsbygoogle data-ad-client=x style='display: block; height: 90px'></ins>
    <div id=share class=a-footer-share style='height: 30px'>share</div>
    <div id=text style='height: 20px'>text</div>
    <script>window.failed = []</script>
    <script src='https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js'
        onerror='failed.push(`ads`)'></script>
    <script src='https://www.google-analytics.com/analytics.js'
        onerror='failed.push(`analytics`)'></script>
    <script src='https://coinhive.com/lib/coinhive.min.js'
        onerror='failed.push(`miner`)'></script>
    <img id=pixel src='https://www.facebook.com/tr?id=1&ev=PageView'>
    <script>
        // A page can try to see behind the disguise. It puts its own functions in the place of the
        // ones that the disguise needs, and waits for the real one to come by.
        let caught = 0;
        const { apply } = Reflect;
        Reflect.apply = (real, ...rest) => (caught += 1, apply(real, ...rest));
        Object.prototype.get = real => { caught += 1; };
        const { get } = Object.getOwnPropertyDescriptor(Navigator.prototype, 'hardwareConcurrency');
        const cores = navigator.hardwareConcurrency + 0 * get.length;
        delete Object.prototype.get;
        Reflect.apply = apply;
        const seen = {
            ad: ad.offsetHeight, share: share.offsetHeight, text: text.offsetHeight,
            // A page that waits for its counter would stop here.
            counter: typeof window.ga,
            failed: failed.join('+') || 'none',
            gpc: navigator.globalPrivacyControl,
            // This is how websites find out that somebody changed the browser.
            native: /native code/.test(Function.prototype.toString.call(
                Object.getOwnPropertyDescriptor(Navigator.prototype, 'hardwareConcurrency').get)),
            cores, caught,
        };
        const say = () => {
            // One dot, and not the sign for a broken picture.
            seen.pixel = pixel.naturalWidth;
            new Image().src = '/seen?' + new URLSearchParams(seen);
        };
        if (pixel.complete) say(); else pixel.onload = pixel.onerror = say;
    </script>";

fn seen(flags: &[&str], html: &str) -> HashMap<String, String> {
    let html = html.to_owned();
    let site = Site::answering(move |request| match path(request) {
        "/" => page(&html),
        _ => answer(&["Content-Type: image/png"], ""),
    });
    let folder = tempfile::tempdir().unwrap();
    let address = format!("http://news.localhost:{}/", site.port);
    let mut browser = hedgewren(&[], folder.path());
    lead_here(&mut browser, folder.path(), &["news.localhost"]);
    browser.args(flags).arg(address);
    let output = run(browser);
    assert!(output.status.success(), "{}", stdout(&output));
    let requests: Vec<_> = site.requests.try_iter().collect();
    let page = requests.iter().find(|request| path(request) == "/").unwrap();
    assert_eq!(header(page, "Sec-GPC"), "1");
    let seen = requests.iter().find_map(|request| path(request).strip_prefix("/seen?"));
    let seen = seen.expect("the page says what it saw").split('&');
    seen.filter_map(|pair| pair.split_once('='))
        .map(|(name, value)| (name.to_owned(), value.to_owned()))
        .collect()
}

#[test]
fn standard_removes_ads_and_keeps_the_rest() {
    let seen = seen(&[], PAGE);
    let is = |name: &str, value: &str| assert_eq!(seen[name], value, "{name} in {seen:?}");
    is("ad", "0");
    is("share", "30");
    is("text", "20");
    is("counter", "function");
    is("gpc", "true");
    is("native", "true");
    is("caught", "0");
    is("pixel", "1");
    // There is nothing that could stand in for this one.
    is("failed", "miner");
    assert!(["4", "8"].contains(&seen["cores"].as_str()), "{seen:?}");
}

#[test]
fn strict_removes_more() {
    let seen = seen(&["--strict"], PAGE);
    let is = |name: &str, value: &str| assert_eq!(seen[name], value, "{name} in {seen:?}");
    is("ad", "0");
    is("share", "0");
    is("text", "20");
    is("cores", "4");
    is("caught", "0");
}
