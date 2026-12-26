// Stands in for the ads of Google. There are places for ads, and nothing ever comes.
(() => {
    const self = methods => {
        const thing = {};
        for (const name of methods) thing[name] = () => thing;
        return thing;
    };
    const list = () => [];
    const nothing = () => null;
    const slot = (path = '', size = [], id = '') => Object.assign(self([
        'addService', 'clearCategoryExclusions', 'clearTargeting', 'defineSizeMapping',
        'setCategoryExclusion', 'setClickUrl', 'setCollapseEmptyDiv', 'setConfig', 'setForceSafeFrame',
        'setSafeFrameConfig', 'setTargeting', 'set', 'updateTargetingFromMap',
    ]), {
        get: nothing, getAdUnitPath: () => path, getAttributeKeys: list, getCategoryExclusions: list,
        getDomId: () => id, getResponseInformation: nothing, getSlotElementId: () => id,
        getSlotId: () => ({ getDomId: () => id, getId: () => path, getName: () => path }),
        getTargeting: list, getTargetingKeys: list, getSizes: () => size,
    });
    const service = () => Object.assign(self([
        'addEventListener', 'clear', 'clearCategoryExclusions', 'clearTagForChildDirectedTreatment',
        'clearTargeting', 'collapseEmptyDivs', 'disableInitialLoad', 'display', 'enableAsyncRendering',
        'enableLazyLoad', 'enableSingleRequest', 'enableSyncRendering', 'enableVideoAds', 'refresh',
        'removeEventListener', 'set', 'setCategoryExclusion', 'setCentering', 'setCookieOptions',
        'setForceSafeFrame', 'setLocation', 'setPrivacySettings', 'setPublisherProvidedId',
        'setRequestNonPersonalizedAds', 'setSafeFrameConfig', 'setTagForChildDirectedTreatment',
        'setTargeting', 'setVideoContent', 'updateCorrelator', 'setRefreshUnfilledSlots',
    ]), {
        get: nothing, getAttributeKeys: list, getSlots: list, getTargeting: list,
        getTargetingKeys: list, isInitialLoadDisabled: () => true,
    });
    const [pubads, companion, content] = [service(), service(), service()];
    const mapping = () => {
        const thing = { addSize: () => thing, build: nothing };
        return thing;
    };
    const tag = window.googletag = window.googletag || {};
    const queue = tag.cmd ?? [];
    Object.assign(tag, {
        apiReady: true, pubadsReady: true, companionAds: () => companion, content: () => content,
        pubads: () => pubads, defineSlot: slot, defineOutOfPageSlot: (path, id) => slot(path, [], id),
        destroySlots() {}, disablePublisherConsole() {}, display() {}, enableServices() {},
        getVersion: () => '', setAdIframeTitle() {}, setConfig() {}, sizeMapping: mapping,
        enums: { OutOfPageFormat: {}, TrafficSource: {} },
    });
    const run = task => { try { task(); } catch { /* The page has to live with it. */ } };
    tag.cmd = { push: (...tasks) => { tasks.forEach(run); return 1; } };
    while (queue.length) run(queue.shift());
})();
