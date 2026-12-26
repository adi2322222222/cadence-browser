// Stands in for the old Google Analytics.
(() => {
    const nothing = () => {};
    const tracker = new Proxy({}, {
        get: (_, name) => name === '_getLinkerUrl' ? address => address : nothing,
    });
    const run = words => {
        if (typeof words === 'function') return void words();
        if (!Array.isArray(words)) return;
        if (words[0] === '_link' && typeof words[1] === 'string') location.assign(words[1]);
        if (words[0] === '_set' && words[1] === 'hitCallback' && typeof words[2] === 'function') words[2]();
    };
    const queue = Array.isArray(window._gaq) ? window._gaq : [];
    window._gaq = { push: (...all) => all.forEach(run), _createAsyncTracker: () => tracker,
        _getAsyncTracker: () => tracker };
    window._gat = { _createTracker: () => tracker, _getTracker: () => tracker,
        _getTrackerByName: () => tracker, _anonymizeIP: nothing };
    queue.forEach(run);
})();
