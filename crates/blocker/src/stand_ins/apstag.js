// Stands in for the ads of Amazon.
(() => {
    const queue = window.apstag?._Q ?? [];
    const bids = (_, done) => setTimeout(() => done?.([]), 1);
    window.apstag = { _Q: [], init() {}, setDisplayBids() {}, targetingKeys: () => [], fetchBids: bids };
    for (const [name, words] of queue) if (name === 'f') bids(...words);
})();
