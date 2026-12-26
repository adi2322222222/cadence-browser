// Stands in for the ads that Google puts into pages. The page sees that its places are taken.
(() => {
    const fill = () => {
        for (const place of document.querySelectorAll('.adsbygoogle:not([data-ad-status])')) {
            place.setAttribute('data-adsbygoogle-status', 'done');
            place.setAttribute('data-ad-status', 'filled');
        }
    };
    window.adsbygoogle = { loaded: true, push: fill };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', fill);
    else fill();
})();
