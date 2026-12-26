// Stands in for Google Analytics. Pages wait for the callbacks before they follow a link.
(() => {
    const nothing = () => {};
    const tracker = new Proxy({}, { get: (_, name) => name === 'get' ? () => '' : nothing });
    const name = window.GoogleAnalyticsObject || 'ga';
    const queue = window[name]?.q;
    const ga = (...words) => {
        const last = words.at(-1);
        if (typeof last === 'function') return void setTimeout(last, 0, tracker);
        if (typeof words[0] === 'function') return void setTimeout(words[0], 0, tracker);
        if (typeof last?.hitCallback === 'function') setTimeout(last.hitCallback, 0);
    };
    Object.assign(ga, {
        create: () => tracker, getByName: () => tracker, getAll: () => [tracker], remove: nothing,
        loaded: true,
    });
    window[name] = ga;
    for (const words of queue ?? []) ga(...words);
    // Some websites hide themselves until this runs.
    window.dataLayer?.hide?.end?.();
})();
