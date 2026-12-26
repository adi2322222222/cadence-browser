// Stands in for Google Tag Manager.
(() => {
    window.ga = window.ga || (() => {});
    const layer = window.dataLayer;
    if (!layer) return;
    const run = entry => {
        if (typeof entry?.eventCallback === 'function') setTimeout(entry.eventCallback, 1);
        const options = entry?.[2];
        if (typeof options?.event_callback === 'function') setTimeout(options.event_callback, 1);
    };
    if (Array.isArray(layer)) {
        layer.push = (...entries) => { entries.forEach(run); return layer.length; };
        layer.forEach(run);
    }
    layer.hide?.end?.();
})();
