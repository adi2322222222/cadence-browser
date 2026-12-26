// The scripts that disarm ad walls, pop-ups and banners.
//
// The lists of uBlock Origin call them by name, with a few words of what to look for. The names and
// what they mean come from uBlock Origin's documentation; everything below is written for Hedgewren.
// What a list says is only compared with, or put into a page as plain data. A script whose first name
// starts with "trusted-" takes any text, and with that, a list could change what the page's own scripts
// do. So only rules that came with the browser can name it.
//
// Each part starts with "/// " and the names of the script, or "/// tool" and the name of a helper.
// After a colon, it says which helpers it needs. `scripts.rs` cuts the file at these lines.

/// tool finder
function finder(text) {
    // "!" in front turns it around, and /…/ is a regular expression. Nothing at all fits everything.
    text = String(text ?? '');
    const isNot = text.startsWith('!');
    if (isNot) text = text.slice(1);
    const parts = /^\/(.+)\/([gimsuy]*)$/s.exec(text);
    let fits = other => other.includes(text);
    if (parts) {
        const expression = new RegExp(parts[1], parts[2].replace(/[gy]/g, ''));
        fits = other => expression.test(other);
    }
    const find = other => fits(String(other)) !== isNot;
    find.isEmpty = text === '';
    return find;
}

/// tool isThing
function isThing(value) {
    return (typeof value === 'object' && value !== null) || typeof value === 'function';
}

/// tool atProperty : isThing
function atProperty(owner, chain, install) {
    // Calls `install` with the owner and the name of the last part, as soon as there is an owner.
    const dot = chain.indexOf('.');
    if (dot === -1) return install(owner, chain);
    const [name, rest] = [chain.slice(0, dot), chain.slice(dot + 1)];
    let value = owner[name];
    if (isThing(value)) return atProperty(value, rest, install);
    const old = Object.getOwnPropertyDescriptor(owner, name);
    if (old && !old.configurable) return;
    Object.defineProperty(owner, name, {
        get: () => value,
        set(next) {
            old?.set?.call(this, next);
            value = next;
            if (isThing(next)) atProperty(next, rest, install);
        },
        configurable: true,
        enumerable: true,
    });
}

/// tool guard
function guard(owner, name, onRead, onWrite) {
    // Everything goes on as before, but someone hears about it first.
    let [holder, found] = [owner, undefined];
    while (holder && !found) {
        found = Object.getOwnPropertyDescriptor(holder, name);
        if (!found) holder = Object.getPrototypeOf(holder);
    }
    if (holder === owner && found && !found.configurable) return;
    let value = found?.value;
    Object.defineProperty(owner, name, {
        get() {
            onRead?.();
            return found?.get ? found.get.call(this) : value;
        },
        set(next) {
            onWrite?.();
            if (found?.set) found.set.call(this, next);
            else value = next;
        },
        configurable: true,
        enumerable: found?.enumerable ?? true,
    });
}

/// tool stopper
function stopper() {
    // Ends a script of the page without a message in the console.
    const secret = Math.random().toString(36).slice(2);
    window.addEventListener('error', event => {
        if (!String(event.message).includes(secret)) return;
        event.stopImmediatePropagation();
        event.preventDefault();
    }, true);
    return () => { throw new ReferenceError(secret); };
}

/// tool whenReady
function whenReady(stage, run) {
    // The stages are the ones of `document.readyState`, or their numbers.
    const stages = { loading: 1, asap: 1, interactive: 2, idle: 3, complete: 3, end: 2 };
    const wanted = stages[stage] ?? (Number(stage) || 1);
    if (stages[document.readyState] >= wanted) return run();
    const look = () => {
        if (stages[document.readyState] < wanted) return;
        document.removeEventListener('readystatechange', look);
        run();
    };
    document.addEventListener('readystatechange', look);
}

/// tool keepLooking
function keepLooking(run) {
    // Runs again after the page has changed, at most once per frame.
    let isPlanned = false;
    const plan = () => {
        if (isPlanned) return;
        isPlanned = true;
        requestAnimationFrame(() => {
            isPlanned = false;
            run();
        });
    };
    const start = () => {
        run();
        const watcher = new MutationObserver(plan);
        watcher.observe(document.documentElement, {
            childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id'],
        });
    };
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
    else start();
}

/// tool constant
function constant(text, isTrusted) {
    // The value that a word of a list stands for. Returns nothing for any other text.
    const words = {
        undefined: undefined, false: false, true: true, null: null,
        '': '', "''": '', '""': '', emptyStr: '',
        '[]': [], emptyArr: [], '{}': {}, emptyObj: {},
        yes: 'yes', no: 'no', on: 'on', off: 'off',
        noopFunc: function () {},
        trueFunc: function () { return true; },
        falseFunc: function () { return false; },
        nullFunc: function () { return null; },
        noopArray: function () { return []; },
        noopCallbackFunc: function () { return function () {}; },
        throwFunc: function () { throw ''; },
        noopPromiseResolve: function () { return Promise.resolve(new Response()); },
        noopPromiseReject: function () { return Promise.reject(); },
    };
    if (Object.hasOwn(words, text)) return { value: words[text] };
    if (/^-?\d+(\.\d+)?$/.test(text)) {
        const number = Number(text);
        if (isTrusted || Math.abs(number) <= 0x7FFF) return { value: number };
    }
    if (!isTrusted) return undefined;
    try {
        if (text.startsWith('json:')) return { value: JSON.parse(text.slice(5)) };
        if (/^\{.*\}$/s.test(text)) return { value: JSON.parse(text).value };
    } catch { /* It is only text then. */ }
    return { value: text };
}

/// tool putConstant : atProperty constant whenReady
function putConstant(isTrusted, chain, text, ...options) {
    const found = constant(text, isTrusted);
    if (!found || !chain) return;
    const { value } = found;
    let fixed = value;
    const as = options.includes('as') ? options[options.indexOf('as') + 1] : options[0];
    if (as === 'function' || as === 'asFunction') fixed = () => value;
    if (as === 'callback' || as === 'asCallback') fixed = () => () => value;
    if (as === 'resolved' || as === 'asResolved') fixed = Promise.resolve(value);
    if (as === 'rejected' || as === 'asRejected') fixed = Promise.reject(value);
    // The page meant something else by this name.
    const isOther = value => value !== undefined && value !== null
        && fixed !== undefined && fixed !== null && typeof value !== typeof fixed;
    const put = () => atProperty(window, chain, (owner, name) => {
        const old = Object.getOwnPropertyDescriptor(owner, name);
        if (old && !old.configurable && !old.writable) return;
        if (isOther(owner[name])) return;
        if (old && !old.configurable) {
            owner[name] = fixed;
            return;
        }
        Object.defineProperty(owner, name, {
            get: () => fixed,
            set(next) {
                old?.set?.call(this, next);
                if (isOther(next)) fixed = next;
            },
            configurable: true,
            enumerable: old?.enumerable ?? true,
        });
    });
    whenReady(options.find(option => /^(\d|complete|interactive)$/.test(option)) ?? 1, put);
}

/// set-constant.js set.js
/// : putConstant
function setConstant(...args) {
    putConstant(false, ...args);
}

/// trusted-set-constant.js trusted-set.js
/// : putConstant
function trustedSetConstant(...args) {
    putConstant(true, ...args);
}

/// abort-on-property-read.js aopr.js
/// : atProperty stopper
function abortOnPropertyRead(chain) {
    const stop = stopper();
    atProperty(window, chain, (owner, name) => {
        const old = Object.getOwnPropertyDescriptor(owner, name);
        if (old && !old.configurable) return;
        Object.defineProperty(owner, name, { get: stop, set() {}, configurable: true });
    });
}

/// abort-on-property-write.js aopw.js
/// : atProperty stopper
function abortOnPropertyWrite(chain) {
    const stop = stopper();
    atProperty(window, chain, (owner, name) => {
        const old = Object.getOwnPropertyDescriptor(owner, name);
        if (old && !old.configurable) return;
        delete owner[name];
        Object.defineProperty(owner, name, { set: stop, configurable: true });
    });
}

/// abort-current-script.js acs.js abort-current-inline-script.js acis.js
/// : atProperty guard finder stopper
function abortCurrentScript(chain, needle, context) {
    const stop = stopper();
    const [fits, isFrom] = [finder(needle), finder(context)];
    const contents = script => {
        const { textContent, src } = script;
        if (textContent.trim() || !src.startsWith('data:')) return textContent;
        const [kind, data] = src.split(/,(.*)/s);
        try {
            return kind.endsWith(';base64') ? atob(data) : decodeURIComponent(data);
        } catch {
            return '';
        }
    };
    const look = () => {
        const script = document.currentScript;
        if (!(script instanceof HTMLScriptElement)) return;
        if (!isFrom.isEmpty && !isFrom(script.src)) return;
        if (fits(contents(script))) stop();
    };
    atProperty(window, chain, (owner, name) => guard(owner, name, look, look));
}

/// abort-on-stack-trace.js aost.js
/// : atProperty guard onStack stopper
function abortOnStackTrace(chain, needle) {
    const stop = stopper();
    const look = () => { if (onStack(needle)) stop(); };
    atProperty(window, chain, (owner, name) => guard(owner, name, look, look));
}

/// tool onStack : finder
function onStack(needle) {
    // Whether one of the scripts that led here fits.
    const page = location.href.replace(/#.*/, '');
    const lines = String(new Error().stack).split('\n').slice(2).map(line => {
        const [, name, place] = /^(.*?)@(.*)$/.exec(line) ?? [line, '', line];
        const from = place.startsWith(page) ? place.replace(page, 'inlineScript')
            : /^(debugger eval|about:|javascript:)/.test(place) ? 'injectedScript' : place;
        return `${name} ${from}`.trim();
    });
    return finder(needle)([`stackDepth:${lines.length}`, ...lines].join('\t'));
}

/// addEventListener-defuser.js aeld.js prevent-addEventListener.js
/// : finder whenReady
function preventListener(kind, needle, ...options) {
    const [isKind, fits] = [finder(kind), finder(needle)];
    const place = options.includes('elements') ? options[options.indexOf('elements') + 1] : '';
    const isPlace = target => {
        if (!place) return true;
        if (place === 'window') return target === window;
        if (place === 'document') return target === document;
        return target instanceof Element && target.matches(place);
    };
    const text = handler => {
        try {
            return String(typeof handler === 'function' ? handler : handler?.handleEvent);
        } catch {
            return '';
        }
    };
    if (isKind.isEmpty && fits.isEmpty) return;
    const stage = options.includes('runAt') ? options[options.indexOf('runAt') + 1] : 1;
    whenReady(stage, () => {
        const { prototype } = EventTarget;
        prototype.addEventListener = new Proxy(prototype.addEventListener, {
            apply(target, self, args) {
                const [name, handler] = args;
                if (isKind(name) && fits(text(handler)) && isPlace(self ?? window)) return undefined;
                return Reflect.apply(target, self, args);
            },
        });
    });
}

/// tool preventTimer : finder
function preventTimer(name, needle, delay) {
    const fits = finder(needle);
    const wait = String(delay ?? '');
    const isNot = wait.startsWith('!');
    const [least, most] = wait.replace('!', '').split('-').map(Number);
    const isWait = time => wait === '' || isNot !== (most === undefined
        ? Number(time) === least : Number(time) >= least && Number(time) <= (most || Infinity));
    if (fits.isEmpty && wait === '') return;
    window[name] = new Proxy(window[name], {
        apply(target, self, args) {
            const [run, time = 0] = args;
            if (fits(run) && isWait(time)) args[0] = function () {};
            return Reflect.apply(target, self, args);
        },
    });
}

/// no-setTimeout-if.js nostif.js prevent-setTimeout.js setTimeout-defuser.js
/// : preventTimer
function preventTimeout(needle, delay) {
    preventTimer('setTimeout', needle, delay);
}

/// no-setInterval-if.js nosiif.js prevent-setInterval.js setInterval-defuser.js
/// : preventTimer
function preventInterval(needle, delay) {
    preventTimer('setInterval', needle, delay);
}

/// no-requestAnimationFrame-if.js norafif.js prevent-requestAnimationFrame.js
/// : preventTimer
function preventFrame(needle) {
    preventTimer('requestAnimationFrame', needle);
}

/// tool boostTimer : finder
function boostTimer(name, needle, delay, factor) {
    const fits = finder(needle);
    const wanted = delay === '*' ? undefined : Number(delay || 1000);
    const boost = Math.min(Math.max(Number(factor) || 0.05, 0.001), 50);
    window[name] = new Proxy(window[name], {
        apply(target, self, args) {
            const [run, time] = args;
            if ((wanted === undefined || Number(time) === wanted) && fits(run)) args[1] = time * boost;
            return Reflect.apply(target, self, args);
        },
    });
}

/// nano-setTimeout-booster.js nano-stb.js adjust-setTimeout.js
/// : boostTimer
function boostTimeout(needle, delay, factor) {
    boostTimer('setTimeout', needle, delay, factor);
}

/// nano-setInterval-booster.js nano-sib.js adjust-setInterval.js
/// : boostTimer
function boostInterval(needle, delay, factor) {
    boostTimer('setInterval', needle, delay, factor);
}

/// tool requestFinder : finder
function requestFinder(text) {
    // Either what the address has to have, or pairs such as "method:POST url:/ads/".
    const parts = String(text ?? '').split(/\s+(?=\w+:)/).map(part => {
        const [, name, value] = /^(url|method|mode|body|destination|referrer|credentials):(.*)$/s
            .exec(part) ?? [undefined, 'url', part];
        return [name, finder(value)];
    });
    return details => parts.every(([name, fits]) => fits(details[name] ?? ''));
}

/// tool answerBody
function answerBody(text) {
    const words = {
        '': '', emptyStr: '', emptyObj: '{}', emptyArr: '[]', true: 'true', false: 'false',
    };
    const length = /^length:(\d+)/.exec(text ?? '');
    if (length) return ' '.repeat(Math.min(Number(length[1]), 500_000));
    return words[text ?? ''] ?? '';
}

/// no-fetch-if.js prevent-fetch.js trusted-prevent-fetch.js
/// : requestFinder answerBody
function preventFetch(needle, body, type) {
    if (!needle) return;
    const fits = requestFinder(needle);
    window.fetch = new Proxy(window.fetch, {
        apply(target, self, args) {
            const [what, init] = args;
            const details = what instanceof Request
                ? { url: what.url, method: what.method, mode: what.mode, body: init?.body }
                : { url: String(what), method: init?.method ?? 'GET', mode: init?.mode, body: init?.body };
            let isWanted = true;
            try {
                isWanted = !fits(details);
            } catch { /* The page gets its own error. */ }
            if (isWanted) return Reflect.apply(target, self, args);
            const answer = new Response(answerBody(body), { status: 200, statusText: 'OK' });
            Object.defineProperties(answer, {
                url: { value: details.url },
                type: { value: /^(basic|cors|opaque)$/.test(type) ? type : 'basic' },
            });
            return Promise.resolve(answer);
        },
    });
}

/// no-xhr-if.js prevent-xhr.js trusted-prevent-xhr.js
/// : requestFinder answerBody
function preventXhr(needle, body) {
    if (!needle) return;
    const fits = requestFinder(needle);
    const unwanted = new WeakMap();
    const { prototype } = XMLHttpRequest;
    prototype.open = new Proxy(prototype.open, {
        apply(target, self, args) {
            const [method, url] = args;
            unwanted.delete(self);
            if (fits({ method, url: String(url) })) unwanted.set(self, String(url));
            return Reflect.apply(target, self, args);
        },
    });
    prototype.send = new Proxy(prototype.send, {
        apply(target, self, args) {
            const url = unwanted.get(self);
            if (url === undefined) return Reflect.apply(target, self, args);
            const text = answerBody(body);
            let response = text;
            if (self.responseType === 'json') {
                try { response = JSON.parse(text); } catch { response = null; }
            }
            if (self.responseType === 'arraybuffer') response = new TextEncoder().encode(text).buffer;
            if (self.responseType === 'blob') response = new Blob([text]);
            Object.defineProperties(self, {
                readyState: { value: 4 }, status: { value: 200 }, statusText: { value: 'OK' },
                responseURL: { value: url }, response: { value: response },
                responseText: { value: text },
            });
            for (const name of ['readystatechange', 'load', 'loadend']) {
                setTimeout(() => self.dispatchEvent(new ProgressEvent(name)), 1);
            }
            return undefined;
        },
    });
}

/// no-window-open-if.js nowoif.js prevent-window-open.js window.open-defuser.js
/// : finder
function preventWindowOpen(needle, delay) {
    // Old rules say "0" for "all but these".
    const isOld = needle === '0' || needle === '1';
    const fits = finder(isOld ? '' : needle);
    window.open = new Proxy(window.open, {
        apply(target, self, args) {
            if (!fits(args.join(' '))) return Reflect.apply(target, self, args);
            if (!delay) return null;
            // The page looks whether its window is really there.
            const answer = {
                closed: false, close() { this.closed = true; }, focus() {}, blur() {}, moveTo() {},
                resizeTo() {}, postMessage() {}, addEventListener() {}, opener: window, name: '',
                location: { href: String(args[0] ?? 'about:blank'), replace() {}, assign() {} },
                document: { write() {}, close() {}, open() {}, body: {} }, innerHeight: 600,
                innerWidth: 800, outerHeight: 700, outerWidth: 800,
            };
            return answer;
        },
    });
}

/// tool eachNode
function eachNode(kind, run) {
    // Looks at the nodes of this kind, before the page can run them.
    const fits = kind.startsWith('/') ? new RegExp(kind.slice(1, kind.lastIndexOf('/')), 'i')
        : new RegExp(`^${kind.replace(/[^\w#-]/g, '')}$`, 'i');
    const look = node => { if (fits.test(node.nodeName)) run(node); };
    const watcher = new MutationObserver(changes => {
        for (const { addedNodes } of changes) {
            for (const node of addedNodes) {
                look(node);
                if (node.parentNode && fits.test(node.parentNode.nodeName)) run(node.parentNode);
            }
        }
    });
    watcher.observe(document, { childList: true, subtree: true });
    for (const node of document.querySelectorAll('*')) look(node);
}

/// remove-node-text.js rmnt.js
/// : eachNode finder
function removeNodeText(kind, needle, ...options) {
    const others = [needle];
    for (let i = 0; i < options.length; i++) {
        if (options[i] === 'includes' || options[i] === 'condition') others.push(options[++i]);
    }
    const all = others.map(finder);
    eachNode(kind, node => {
        const text = node.textContent;
        if (text && all.every(fits => fits(text))) node.textContent = '';
    });
}

/// trusted-replace-node-text.js trusted-rpnt.js replace-node-text.js rpnt.js
/// : eachNode finder
function replaceNodeText(kind, needle, replacement = '', ...options) {
    // A list may put a word or a number into a script of the page, but no code of its own.
    const isPlain = replacement.length <= 60
        && !/=>|function|`|import|eval|fetch|https?:|\bnew\b|\.\w+\s*\(/.test(replacement);
    if (!isPlain) return;
    const parts = /^\/(.+)\/([gimsuy]*)$/s.exec(needle);
    const wanted = parts ? new RegExp(parts[1], parts[2]) : needle;
    const at = options.indexOf('condition');
    const fits = finder(at === -1 ? '' : options[at + 1]);
    eachNode(kind, node => {
        const text = node.textContent;
        if (!text || !fits(text)) return;
        const next = text.replace(wanted, replacement);
        if (next !== text) node.textContent = next;
    });
}

/// tool removeFromElements : keepLooking whenReady
function removeFromElements(names, selector, behaviour, remove) {
    const all = names.split(/\s*\|\s*/);
    const run = () => {
        for (const name of all) {
            const place = selector || (remove === 'class' ? `.${CSS.escape(name)}` : `[${CSS.escape(name)}]`);
            try {
                for (const element of document.querySelectorAll(place)) {
                    if (remove === 'class') element.classList.remove(name);
                    else element.removeAttribute(name);
                }
            } catch { return; }
        }
    };
    if (/\bstay\b/.test(behaviour)) keepLooking(run);
    else whenReady(/\bcomplete\b/.test(behaviour) ? 3 : 2, run);
}

/// remove-attr.js ra.js
/// : removeFromElements
function removeAttr(names, selector = '', behaviour = '') {
    removeFromElements(names, selector, behaviour, 'attribute');
}

/// remove-class.js rc.js
/// : removeFromElements
function removeClass(names, selector = '', behaviour = '') {
    removeFromElements(names, selector, behaviour, 'class');
}

/// trusted-set-attr.js set-attr.js
/// : keepLooking
function setAttr(selector, name, value = '') {
    if (/^on|^(src|href|srcdoc|action|formaction)$/i.test(name) && value !== '') return;
    const copied = /^\[(.+)\]$/.exec(value);
    keepLooking(() => {
        for (const element of document.querySelectorAll(selector)) {
            const next = copied ? element.getAttribute(copied[1]) ?? '' : value;
            if (element.getAttribute(name) !== next) element.setAttribute(name, next);
        }
    });
}

/// tool pruner : isThing onStack
function pruner(paths, needed, stack) {
    // Takes parts out of data. "[]" and "{}" stand for all of a list or a thing, "*" for any name,
    // and "[-]" takes out the whole entry.
    const split = text => String(text ?? '').split(/\s+/).filter(Boolean).map(path => path.split('.'));
    const [unwanted, required] = [split(paths), split(needed)];
    const has = (value, path) => {
        if (path.length === 0) return true;
        if (!isThing(value)) return false;
        const [first, ...rest] = path;
        if (/^(\[\]|\{\}|\*|\[-\]|\{-\})$/.test(first)) {
            return Object.values(value).some(part => has(part, rest));
        }
        return Object.hasOwn(value, first) && has(value[first], rest);
    };
    const remove = (value, path) => {
        if (!isThing(value)) return false;
        const [first, ...rest] = path;
        if (first === '[-]' || first === '{-}') {
            let isChanged = false;
            for (const key of Object.keys(value).reverse()) {
                if (!has(value[key], rest)) continue;
                if (Array.isArray(value)) value.splice(Number(key), 1);
                else delete value[key];
                isChanged = true;
            }
            return isChanged;
        }
        const keys = /^(\[\]|\{\}|\*)$/.test(first) ? Object.keys(value)
            : Object.hasOwn(value, first) ? [first] : [];
        if (rest.length === 0) {
            for (const key of keys) delete value[key];
            return keys.length > 0;
        }
        let isChanged = keys.map(key => remove(value[key], rest)).includes(true);
        // A star also stands for any number of names in between.
        if (first === '*') isChanged = Object.values(value).map(part => remove(part, path)).includes(true) || isChanged;
        return isChanged;
    };
    return data => {
        if (!isThing(data) || unwanted.length === 0) return false;
        if (!required.every(path => has(data, path))) return false;
        if (stack && !onStack(stack)) return false;
        return unwanted.map(path => remove(data, path)).includes(true);
    };
}

/// json-prune.js
/// : pruner
function jsonPrune(paths, needed, stack) {
    const prune = pruner(paths, needed, stack);
    JSON.parse = new Proxy(JSON.parse, {
        apply(target, self, args) {
            const data = Reflect.apply(target, self, args);
            prune(data);
            return data;
        },
    });
    const { prototype } = Response;
    prototype.json = new Proxy(prototype.json, {
        apply: (target, self, args) => Reflect.apply(target, self, args).then(data => {
            prune(data);
            return data;
        }),
    });
}

/// tool changeAnswers : requestFinder
function changeAnswers(where, needle, change) {
    // `change` gets the text of an answer and returns another one, or nothing.
    const fits = requestFinder(needle);
    if (where === 'fetch') {
        window.fetch = new Proxy(window.fetch, {
            apply(target, self, args) {
                const answer = Reflect.apply(target, self, args);
                const [what, init] = args;
                const url = what instanceof Request ? what.url : String(what);
                if (!fits({ url, method: init?.method ?? 'GET' })) return answer;
                return answer.then(async before => {
                    const text = change(await before.clone().text());
                    if (text === undefined) return before;
                    const { status, statusText, headers } = before;
                    const after = new Response(text, { status, statusText, headers });
                    Object.defineProperties(after, {
                        url: { value: before.url }, type: { value: before.type },
                    });
                    return after;
                });
            },
        });
        return;
    }
    const known = new WeakMap();
    const { prototype } = XMLHttpRequest;
    prototype.open = new Proxy(prototype.open, {
        apply(target, self, args) {
            known.delete(self);
            if (fits({ method: args[0], url: String(args[1]) })) known.set(self, new Map());
            return Reflect.apply(target, self, args);
        },
    });
    for (const name of ['response', 'responseText']) {
        const { get } = Object.getOwnPropertyDescriptor(prototype, name);
        Object.defineProperty(prototype, name, {
            get() {
                const value = get.call(this);
                const answers = known.get(this);
                if (!answers || this.readyState !== 4) return value;
                const isJson = typeof value === 'object' && this.responseType === 'json';
                if (typeof value !== 'string' && !isJson) return value;
                const text = isJson ? JSON.stringify(value) : value;
                if (!answers.has(text)) answers.set(text, change(text) ?? text);
                return isJson ? JSON.parse(answers.get(text)) : answers.get(text);
            },
            configurable: true,
            enumerable: true,
        });
    }
}

/// tool pruneAnswers : changeAnswers pruner
function pruneAnswers(where, paths, needed, ...options) {
    const at = options.indexOf('propsToMatch');
    const prune = pruner(paths, needed);
    changeAnswers(where, at === -1 ? '' : options[at + 1], text => {
        try {
            const data = JSON.parse(text);
            return prune(data) ? JSON.stringify(data) : undefined;
        } catch {
            return undefined;
        }
    });
}

/// json-prune-fetch-response.js
/// : pruneAnswers
function jsonPruneFetch(...args) {
    pruneAnswers('fetch', ...args);
}

/// json-prune-xhr-response.js
/// : pruneAnswers
function jsonPruneXhr(...args) {
    pruneAnswers('xhr', ...args);
}

/// tool replaceInAnswers : changeAnswers
function replaceInAnswers(where, needle, replacement = '', request = '') {
    if (!needle) return;
    const parts = /^\/(.+)\/([gimsuy]*)$/s.exec(needle);
    const wanted = needle === '*' ? /[^]*/ : parts ? new RegExp(parts[1], parts[2]) : needle;
    changeAnswers(where, request, text => text.replace(wanted, replacement));
}

/// trusted-replace-fetch-response.js trusted-rpfr.js
/// : replaceInAnswers
function replaceFetchAnswer(...args) {
    replaceInAnswers('fetch', ...args);
}

/// trusted-replace-xhr-response.js
/// : replaceInAnswers
function replaceXhrAnswer(...args) {
    replaceInAnswers('xhr', ...args);
}

/// noeval-if.js prevent-eval-if.js
/// : finder
function preventEval(needle) {
    const fits = finder(needle);
    window.eval = new Proxy(window.eval, {
        apply(target, self, args) {
            if (fits(args[0])) return undefined;
            return Reflect.apply(target, self, args);
        },
    });
}

/// noeval.js silent-noeval.js
function noEval() {
    window.eval = new Proxy(window.eval, { apply() {} });
}

/// nobab.js bab-defuser.js
/// : finder
function noBlockAdBlock() {
    const fits = finder('/blockadblock|babasbm|getItem\\(.babn.\\)/');
    window.eval = new Proxy(window.eval, {
        apply(target, self, args) {
            if (!fits(args[0])) return Reflect.apply(target, self, args);
            document.addEventListener('DOMContentLoaded', () => {
                if (document.body) document.body.style.removeProperty('visibility');
            });
            return undefined;
        },
    });
    window.setTimeout = new Proxy(window.setTimeout, {
        apply(target, self, args) {
            if (typeof args[0] === 'string' && /\.bab_elementid.$/.test(args[0])) return 0;
            return Reflect.apply(target, self, args);
        },
    });
}

/// nofab.js fuckadblock.js-3.2.0.js
function noFuckAdBlock() {
    const nothing = function () {};
    const Kind = function () {};
    Object.assign(Kind.prototype, {
        setOption: nothing, options: { set: nothing, get: nothing },
        check: () => false, emitEvent: nothing, clearEvent: nothing,
        on(isFound, run) { if (!isFound) run(); return this; },
        onDetected() { return this; },
        onNotDetected(run) { run(); return this; },
    });
    for (const name of ['FuckAdBlock', 'BlockAdBlock', 'SniffAdBlock']) {
        Object.defineProperty(window, name, { value: Kind });
    }
    for (const name of ['fuckAdBlock', 'blockAdBlock', 'sniffAdBlock']) {
        Object.defineProperty(window, name, { value: new Kind() });
    }
}

/// popads-dummy.js popads.net.js popads.js
function noPopAds() {
    for (const name of ['PopAds', 'popns']) {
        delete window[name];
        Object.defineProperty(window, name, { value: {} });
    }
}

/// tool filled
function filled(text) {
    // Words that stand for the time.
    const now = new Date();
    return String(text)
        .replaceAll('$now$', String(now.getTime()))
        .replaceAll('$currentDate$', now.toString())
        .replaceAll('$currentISODate$', now.toISOString());
}

/// tool isHarmlessValue
function isHarmlessValue(value) {
    return /^\d{1,5}$/.test(value) || [
        '', 'undefined', 'null', 'emptyarr', 'emptyobj', 'emptystr', '{}', '[]', '""', "''",
        'true', 't', 'false', 'f', 'yes', 'y', 'no', 'n', 'ok', 'on', 'off', 'all', 'none',
        'accept', 'accepted', 'approved', 'reject', 'rejected', 'decline', 'declined', 'deny',
        'denied', 'disagree', 'agree', 'allow', 'allowed', 'disallow', 'dismiss', 'dismissed',
        'necessary', 'required', 'essential', 'functional', 'forbidden', 'forever', 'hide',
        'hidden', 'closed', 'close', 'clicked', 'checked', 'done', 'enable', 'enabled', 'disable',
        'disabled', 'essentials', 'false/true', 'notaccepted', 'optout', 'opt-out', 'set', 'show',
        'shown', 'seen', 'session', 'viewed', 'visited', '$now$', '$currentdate$', '$currentisodate$',
    ].includes(value.toLowerCase());
}

/// tool putCookie : filled
function putCookie({ name, value, path = '/', age, domain, isReload }) {
    const isThere = () => document.cookie.split(/;\s*/).some(cookie => cookie.startsWith(`${name}=`));
    if (isThere()) return;
    const parts = [`${name}=${filled(value)}`, `path=${path || '/'}`];
    if (age) parts.push(`max-age=${age}`);
    if (domain) parts.push(`domain=${domain}`);
    if (location.protocol === 'https:') parts.push('Secure');
    document.cookie = parts.join('; ');
    if (isReload && isThere()) location.reload();
}

/// set-cookie.js
/// : putCookie isHarmlessValue
function setCookie(name, value = '', path = '/') {
    if (isHarmlessValue(value)) putCookie({ name, value, path });
}

/// set-cookie-reload.js
/// : putCookie isHarmlessValue
function setCookieReload(name, value = '', path = '/') {
    if (isHarmlessValue(value)) putCookie({ name, value, path, isReload: true });
}

/// tool putTrustedCookie : putCookie
function putTrustedCookie(isReload, name, value = '', time = '', path = '/', ...options) {
    const units = { '1day': 86_400, '1year': 31_536_000 };
    const age = units[time] ?? (Number(time) || undefined);
    const at = options.indexOf('domain');
    putCookie({ name, value, age, path, isReload, domain: at === -1 ? '' : options[at + 1] });
}

/// trusted-set-cookie.js
/// : putTrustedCookie
function trustedSetCookie(...args) {
    putTrustedCookie(false, ...args);
}

/// trusted-set-cookie-reload.js
/// : putTrustedCookie
function trustedSetCookieReload(...args) {
    putTrustedCookie(true, ...args);
}

/// remove-cookie.js cookie-remover.js
/// : finder
function removeCookie(needle) {
    const fits = finder(needle);
    const remove = () => {
        for (const cookie of document.cookie.split(/;\s*/)) {
            const name = cookie.split('=')[0];
            if (!name || !fits(name)) continue;
            const names = location.hostname.split('.');
            const domains = names.map((_, i) => `; domain=.${names.slice(i).join('.')}`);
            for (const domain of ['', ...domains]) {
                for (const path of ['', '; path=/']) {
                    document.cookie = `${name}=; max-age=0${domain}${path}`;
                }
            }
        }
    };
    remove();
    document.addEventListener('DOMContentLoaded', remove);
    window.addEventListener('beforeunload', remove);
}

/// tool putItem : filled isHarmlessValue finder
function putItem(place, isTrusted, key, value = '') {
    if (!isTrusted && value !== '$remove$' && !isHarmlessValue(value)) return;
    try {
        const storage = window[place];
        if (value === '$remove$') {
            const fits = key.startsWith('/') ? finder(key) : name => name === key;
            for (const name of Object.keys(storage)) if (fits(name)) storage.removeItem(name);
            return;
        }
        const words = { emptyArr: '[]', emptyObj: '{}', emptyStr: '', "''": '', '""': '' };
        const next = filled(isTrusted ? value : words[value] ?? value);
        if (storage.getItem(key) !== next) storage.setItem(key, next);
    } catch { /* The page may have no storage. */ }
}

/// set-local-storage-item.js
/// : putItem
function setLocalItem(...args) {
    putItem('localStorage', false, ...args);
}

/// trusted-set-local-storage-item.js
/// : putItem
function trustedSetLocalItem(...args) {
    putItem('localStorage', true, ...args);
}

/// set-session-storage-item.js
/// : putItem
function setSessionItem(...args) {
    putItem('sessionStorage', false, ...args);
}

/// trusted-set-session-storage-item.js
/// : putItem
function trustedSetSessionItem(...args) {
    putItem('sessionStorage', true, ...args);
}

/// trusted-click-element.js
/// : finder
function clickElement(selectors, conditions = '', delay = '') {
    // Clicks one after the other, as soon as each of them is there. For example "Reject all".
    for (const condition of conditions.split(',').map(text => text.trim()).filter(Boolean)) {
        const [, not, place, what] = /^(!?)(cookie|localStorage):(.*)$/s.exec(condition) ?? [];
        if (!place) continue;
        const [name, value = ''] = what.split(/=(.*)/s);
        const [isName, isValue] = [finder(name), finder(value)];
        const pairs = place === 'cookie'
            ? document.cookie.split(/;\s*/).map(cookie => cookie.split(/=(.*)/s))
            : Object.entries(localStorage);
        if (pairs.some(([key, held = '']) => isName(key) && isValue(held)) === (not === '!')) return;
    }
    // A comma inside brackets or quotes belongs to the selector.
    const steps = selectors.split(/\s*,\s*(?![^"[(]*["\])])/).filter(Boolean);
    const find = selector => selector.split(' >>> ').reduce(
        (place, part) => (place?.shadowRoot ?? place)?.querySelector(part), document);
    const end = Date.now() + 10_000 + (Number(delay) || 0);
    const next = () => {
        if (steps.length === 0 || Date.now() > end) return;
        let element = null;
        try {
            element = find(steps[0]);
        } catch {
            return;
        }
        if (element) {
            element.click();
            steps.shift();
        }
        setTimeout(next, element ? 50 : 150);
    };
    const start = () => setTimeout(next, Number(delay) || 1);
    if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', start);
    else start();
}

/// href-sanitizer.js
/// : keepLooking
function hrefSanitizer(selector, source = 'text') {
    // Links that go through a counter lead straight to their goal.
    const [from, ...steps] = source.split(/\s+/);
    const goal = link => {
        if (from === 'text') return link.textContent.trim().replace(/^[^\x21-\x7e]+|\s.*$/gs, '');
        const attribute = /^\[(.+)\]$/.exec(from);
        if (attribute) return link.getAttribute(attribute[1])?.trim();
        if (from.startsWith('?')) return new URL(link.href, location.href).searchParams.get(from.slice(1));
        return undefined;
    };
    const decode = text => steps.reduce((text, step) => {
        if (step === '-base64') return atob(text);
        if (step === '-uricomponent') return decodeURIComponent(text);
        return step.startsWith('?') ? new URL(text).searchParams.get(step.slice(1)) : text;
    }, text);
    keepLooking(() => {
        for (const element of document.querySelectorAll(selector)) {
            const link = element.closest('a');
            if (!link) continue;
            try {
                const address = new URL(decode(goal(link)));
                if (!/^https?:$/.test(address.protocol)) continue;
                if (link.href !== address.href) link.href = address.href;
            } catch { /* There is no other address in it. */ }
        }
    });
}

/// trusted-replace-argument.js
/// : atProperty constant finder
function replaceArgument(chain, position, text, ...options) {
    const found = constant(text, true);
    const index = Number(position);
    if (!found || Number.isNaN(index)) return;
    const at = options.indexOf('condition');
    const fits = finder(at === -1 ? '' : options[at + 1]);
    const change = args => {
        const place = index < 0 ? args.length + index : index;
        let held = args[place];
        try {
            if (typeof held === 'object') held = JSON.stringify(held);
        } catch { /* Compare it as it is. */ }
        if (fits(held)) args[place] = found.value;
        return args;
    };
    atProperty(window, chain, (owner, name) => {
        if (typeof owner[name] !== 'function') return;
        owner[name] = new Proxy(owner[name], {
            apply: (target, self, args) => Reflect.apply(target, self, change(args)),
            construct: (target, args, kind) => Reflect.construct(target, change(args), kind),
        });
    });
}

/// trusted-suppress-native-method.js
/// : atProperty finder onStack stopper
function suppressMethod(chain, signature = '', how = 'abort', stack = '') {
    const stop = stopper();
    const wanted = signature.split(/\s*\|\s*/).map(part => {
        if (part === '') return undefined;
        if (/^"[^]*"$/.test(part)) return finder(part.slice(1, -1));
        if (part === 'array') return Array.isArray;
        if (part === 'object') return value => typeof value === 'object';
        if (part === 'false' || part === 'true') return value => String(value) === part;
        return finder(part);
    });
    const fits = args => wanted.every((fit, i) => !fit || (i < args.length && fit(args[i])));
    atProperty(window, chain, (owner, name) => {
        if (typeof owner[name] !== 'function') return;
        owner[name] = new Proxy(owner[name], {
            apply(target, self, args) {
                if (!fits(args) || (stack && !onStack(stack))) return Reflect.apply(target, self, args);
                return how === 'abort' ? stop() : undefined;
            },
        });
    });
}

/// trusted-prevent-dom-bypass.js
/// : atProperty
function preventBypass(chain, name = '') {
    // Pages take a clean copy of a changed function out of a new frame.
    atProperty(window, chain, (owner, method) => {
        if (typeof owner[method] !== 'function') return;
        owner[method] = new Proxy(owner[method], {
            apply(target, self, args) {
                const result = Reflect.apply(target, self, args);
                for (const frame of args.filter(part => part instanceof HTMLIFrameElement)) {
                    try {
                        if (name) frame.contentWindow[name] = window[name];
                        else Object.defineProperty(frame, 'contentWindow', { value: window });
                    } catch { /* It is a frame of another website. */ }
                }
                return result;
            },
        });
    });
}

/// refresh-defuser.js prevent-refresh.js
function preventRefresh(delay = '') {
    document.addEventListener('DOMContentLoaded', () => {
        const refresh = document.querySelector('meta[http-equiv="refresh" i][content]');
        if (!refresh) return;
        const time = delay === '' ? parseFloat(refresh.content) : Number(delay);
        setTimeout(() => window.stop(), Math.max((time || 0) * 1000 - 500, 0));
    });
}

/// window.name-defuser.js
function noWindowName() {
    if (window === window.top) window.name = '';
}

/// window-close-if.js close-window.js
/// : finder
function closeWindow(needle) {
    const fits = finder(needle);
    if (fits(location.pathname + location.search)) window.close();
}

/// alert-buster.js
function noAlerts() {
    window.alert = new Proxy(window.alert, { apply() {} });
}

/// prevent-innerHTML.js
/// : finder
function preventInnerHTML(selector = '', needle = '') {
    const fits = finder(needle);
    const old = Object.getOwnPropertyDescriptor(Element.prototype, 'innerHTML');
    Object.defineProperty(Element.prototype, 'innerHTML', {
        ...old,
        set(value) {
            if ((!selector || this.matches(selector)) && fits(value)) return;
            old.set.call(this, value);
        },
    });
}

/// disable-newtab-links.js
function noNewTabs() {
    document.addEventListener('click', event => {
        const link = event.target instanceof Element && event.target.closest('a[target="_blank"]');
        if (link) event.preventDefault();
    }, true);
}

/// nowebrtc.js
function noWebRtc() {
    // Hedgewren has no WebRTC at all.
}
