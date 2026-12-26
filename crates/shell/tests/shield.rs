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
        const canvas = document.createElement('canvas');
        [canvas.width, canvas.height] = [64, 64];
        const context = canvas.getContext('2d');
        context.fillStyle = '#336699';
        context.fillRect(0, 0, 64, 64);
        const { data } = context.getImageData(0, 0, 64, 64);
        let changed = 0;
        for (let i = 0; i < data.length; i += 4) {
            changed += data[i] !== 0x33 || data[i + 1] !== 0x66 || data[i + 2] !== 0x99;
        }
        const seen = {
            ad: ad.offsetHeight, share: share.offsetHeight, text: text.offsetHeight,
            // A page that waits for its counter would stop here.
            counter: typeof window.ga,
            failed: failed.join('+') || 'none',
            gpc: navigator.globalPrivacyControl,
            // This is how websites find out that somebody changed the browser.
            native: /native code/.test(Function.prototype.toString.call(
                Object.getOwnPropertyDescriptor(Navigator.prototype, 'hardwareConcurrency').get)),
            cores: navigator.hardwareConcurrency,
            changed: changed > 200 ? 'many' : changed > 0,
            same: canvas.toDataURL() === canvas.toDataURL(),
            drawing: canvas.toDataURL().length > 100,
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
    is("changed", "false");
    is("pixel", "1");
    // There is nothing that could stand in for this one.
    is("failed", "miner");
    assert!(["4", "8"].contains(&seen["cores"].as_str()), "{seen:?}");
}

#[test]
fn strict_removes_more_and_changes_drawings() {
    let seen = seen(&["--strict"], PAGE);
    let is = |name: &str, value: &str| assert_eq!(seen[name], value, "{name} in {seen:?}");
    is("ad", "0");
    is("share", "0");
    is("text", "20");
    is("cores", "4");
    is("changed", "true");
    is("same", "true");
    is("drawing", "true");
}
