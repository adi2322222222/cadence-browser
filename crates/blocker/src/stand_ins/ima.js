// Stands in for the ads that Google puts into videos. It says at once that there are none.
(() => {
    if (window.google?.ima?.VERSION) return;
    const nothing = () => {};
    class Quiet {
        #listeners = new Map();
        addEventListener(kinds, run, _, self) {
            for (const kind of [kinds].flat()) this.#listeners.set(kind, run.bind(self ?? this));
        }
        removeEventListener(kind) { this.#listeners.delete(kind); }
        _tell(kind, event) { this.#listeners.get(kind)?.(event); }
    }
    const plain = extra => {
        class Kind extends Quiet {}
        const known = new Proxy(Kind.prototype, {
            get: (target, name, self) => name in target || typeof name !== 'string'
                ? Reflect.get(target, name, self) : nothing,
        });
        const Quieter = class { constructor() { return Object.assign(Object.create(known), extra); } };
        return Quieter;
    };
    const kinds = names => Object.fromEntries(names.map(name => [name, name]));
    const AdErrorEvent = { Type: { AD_ERROR: 'adError' } };
    const AdError = {
        ErrorCode: { VAST_EMPTY_RESPONSE: 1009 }, Type: { AD_LOAD: 'adLoadError', AD_PLAY: 'adPlayError' },
    };
    class AdsLoader extends Quiet {
        contentComplete() {}
        destroy() {}
        getSettings() { return settings; }
        getVersion() { return '3'; }
        requestAds(_, context) {
            const error = {
                getErrorCode: () => 1009, getVastErrorCode: () => 1009, getInnerError: () => null,
                getMessage: () => 'No ads', getType: () => 'adLoadError', toString: () => 'No ads',
            };
            const event = { type: 'adError', getError: () => error, getUserRequestContext: () => context };
            setTimeout(() => this._tell('adError', event), 0);
        }
    }
    const settings = new (plain())();
    window.google = window.google || {};
    window.google.ima = {
        AdDisplayContainer: plain(), AdError, AdErrorEvent, AdsLoader,
        AdEvent: { Type: kinds(['AD_BREAK_READY', 'AD_CAN_PLAY', 'AD_METADATA', 'ALL_ADS_COMPLETED',
            'CLICK', 'COMPLETE', 'CONTENT_PAUSE_REQUESTED', 'CONTENT_RESUME_REQUESTED', 'FIRST_QUARTILE',
            'IMPRESSION', 'LINEAR_CHANGED', 'LOADED', 'LOG', 'MIDPOINT', 'PAUSED', 'RESUMED',
            'SKIPPABLE_STATE_CHANGED', 'SKIPPED', 'STARTED', 'THIRD_QUARTILE', 'USER_CLOSE',
            'VOLUME_CHANGED', 'VOLUME_MUTED']) },
        AdsManagerLoadedEvent: { Type: { ADS_MANAGER_LOADED: 'adsManagerLoaded' } },
        AdsRenderingSettings: plain(), AdsRequest: plain(), CompanionAdSelectionSettings: plain(),
        ImaSdkSettings: Object.assign(plain(), {
            CompanionBackfillMode: kinds(['ALWAYS', 'ON_MASTER_AD']),
            VpaidMode: { DISABLED: 0, ENABLED: 1, INSECURE: 2 },
        }),
        UiElements: kinds(['AD_ATTRIBUTION', 'COUNTDOWN']), VERSION: '3', settings,
        ViewMode: { FULLSCREEN: 'fullscreen', NORMAL: 'normal' },
    };
})();
