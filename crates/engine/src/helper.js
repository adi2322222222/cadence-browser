// Runs in every page before its own scripts, and adds what Servo 0.9.0 leaves out: links that save
// a file, the files and colours that someone chose, links that open with the middle button, the ways
// to copy that the "Copy" buttons of websites use, and night that comes while a page is open.
//
// A page can change or break all of this for itself. It gains nothing: the browser asks its own
// rules about every file, and a page can copy only right after the person did something in it.
(() => {
    'use strict';
    const say = console.debug.bind(console);
    // The browser puts a secret here, so nothing that a page can change may get to see it.
    const MARK = 'hedgewren-file:';
    const { stringify } = JSON;
    const later = setTimeout.bind(window);
    // How long a page's own file stays after the page is done with it.
    const TIME_TO_SAVE = 60_000;

    // --- Links that save a file ---

    // Scripts look for this property before they make such a link.
    for (const { prototype } of [HTMLAnchorElement, HTMLAreaElement]) {
        if ('download' in prototype) continue;
        Object.defineProperty(prototype, 'download', {
            get() { return this.getAttribute('download') ?? ''; },
            set(name) { this.setAttribute('download', name); },
            enumerable: true,
            configurable: true,
        });
    }

    const seen = new WeakSet();
    const wanted = new Set();

    const isSaveLink = node =>
        (node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement)
        && node.hasAttribute('download') && node.href;

    // Only the website itself may name a file like that. A link to another one stays a link.
    const isOwn = address => {
        try {
            const { protocol, origin } = new URL(address);
            return protocol === 'data:' || origin === location.origin;
        } catch {
            return false;
        }
    };

    const watch = event => {
        if (event.type !== 'click' || seen.has(event)) return;
        const link = event.composedPath().find(isSaveLink);
        if (!link || event.defaultPrevented || !isOwn(link.href)) return;
        seen.add(event);
        // Without the prototype, because the page could add its own `toJSON` there.
        const file = {
            __proto__: null, address: link.href, name: link.download, page: location.origin,
        };
        wanted.add(file.address);

        // Servo would open the file in place of the page. The page must still be able to stop this
        // itself, and mustn't notice that someone else did.
        let isTaken = false;
        const take = () => {
            if (isTaken) return;
            isTaken = true;
            let isStopped = event.defaultPrevented;
            event.preventDefault();
            const stop = () => { isStopped ||= event.cancelable; };
            Object.defineProperties(event, {
                preventDefault: { value: stop, configurable: true },
                defaultPrevented: { get: () => isStopped, configurable: true },
                returnValue: {
                    get: () => !isStopped,
                    set: value => { if (!value) stop(); },
                    configurable: true,
                },
            });
            later(() => {
                if (!isStopped) say('%s', MARK + stringify(file));
            }, 0);
        };
        if (!event.bubbles) return take();
        // The page comes first, unless it keeps the event from getting any further.
        const { currentTarget: place, stopPropagation, stopImmediatePropagation } = event;
        const isLast = other => { if (other === event) take(); };
        place.addEventListener('click', isLast);
        later(() => place.removeEventListener('click', isLast), 0);
        const end = method => () => {
            take();
            method.call(event);
        };
        Object.defineProperties(event, {
            stopPropagation: { value: end(stopPropagation), configurable: true },
            stopImmediatePropagation: {
                value: end(stopImmediatePropagation), configurable: true,
            },
            cancelBubble: {
                get: () => isTaken,
                set: value => { if (value) end(stopPropagation)(); },
                configurable: true,
            },
        });
    };
    window.addEventListener('click', watch, true);

    // A click on a link that is in no page never passes the window.
    const follow = node => {
        if (node instanceof Node && isSaveLink(node) && !node.isConnected) {
            node.getRootNode().addEventListener('click', watch, { capture: true, once: true });
        }
    };
    const { click } = HTMLElement.prototype;
    HTMLElement.prototype.click = function () {
        follow(this);
        return click.call(this);
    };
    const { dispatchEvent } = EventTarget.prototype;
    EventTarget.prototype.dispatchEvent = function (event) {
        if (event?.type === 'click') follow(this);
        return dispatchEvent.call(this, event);
    };

    // Pages throw their files away as soon as someone clicked, which would be too early here.
    const { revokeObjectURL } = URL;
    URL.revokeObjectURL = function (address) {
        const revoke = () => revokeObjectURL.call(URL, address);
        if (wanted.has(String(address))) later(revoke, TIME_TO_SAVE);
        else revoke();
    };

    // --- Files and colours that someone chose for a page ---

    // Servo gives them to the page, but goes on saying that there are none. It looks again when any
    // attribute changes.
    window.addEventListener('input', event => {
        const field = event.composedPath()[0];
        if (!event.isTrusted || !(field instanceof HTMLInputElement) || field.type !== 'file') return;
        field.toggleAttribute('data-hedgewren');
        field.toggleAttribute('data-hedgewren');
    }, true);

    // Servo ends the page if a script sends such a file by itself, but not if it is in the page's
    // memory. A part of a file counts too, and looks like any other data.
    const held = data => data instanceof Blob ? new Blob([data], { type: data.type }) : data;
    const holding = ([target, init, ...rest]) => init?.body instanceof Blob
        ? [target, Object.create(init, { body: { value: held(init.body) } }), ...rest]
        : [target, init, ...rest];
    const { fetch, Request: PageRequest } = window;
    window.fetch = function (...request) {
        return fetch.apply(this, request.length > 1 ? holding(request) : request);
    };
    window.Request = new Proxy(PageRequest, {
        construct: (kind, request, called) =>
            Reflect.construct(kind, request.length > 1 ? holding(request) : request, called),
    });
    PageRequest.prototype.constructor = window.Request;
    const { send } = XMLHttpRequest.prototype;
    XMLHttpRequest.prototype.send = function (data) {
        return send.call(this, held(data));
    };
    const { sendBeacon } = Navigator.prototype;
    Navigator.prototype.sendBeacon = function (address, ...data) {
        return sendBeacon.call(this, address, ...data.map(held));
    };

    // Servo puts the colour into the field, but the page hears nothing of it. While someone chooses,
    // nobody clicks in the page.
    const [again, enough] = [setInterval.bind(window), clearInterval.bind(window)];
    let looking;
    window.addEventListener('click', event => {
        enough(looking);
        const field = event.composedPath()[0];
        if (!(field instanceof HTMLInputElement) || field.type !== 'color') return;
        const before = field.value;
        looking = again(() => {
            if (field.value === before) return;
            enough(looking);
            field.dispatchEvent(new Event('input', { bubbles: true, composed: true }));
            field.dispatchEvent(new Event('change', { bubbles: true }));
        }, 200);
    }, true);

    // --- Links that open in a new tab with the middle button ---

    const open = window.open.bind(window);
    window.addEventListener('auxclick', event => {
        if (event.button !== 1 || !event.isTrusted || event.defaultPrevented) return;
        const link = event.composedPath().find(node =>
            node instanceof HTMLAnchorElement || node instanceof HTMLAreaElement);
        if (link && /^https?:$/.test(link.protocol)) open(link.href, '_blank', 'noopener');
    });

    // --- Night ---

    // When night comes, Servo looks for other styles only below the part of the page that changed
    // last, so most of an open page stays light. A style sheet that goes and comes back at once
    // makes it look at the whole page.
    const night = matchMedia('(prefers-color-scheme: dark)');
    night.addEventListener('change', () => {
        // Servo throws `night` away if nothing here speaks of it.
        const [sheet] = night.media ? document.styleSheets : [];
        if (!sheet) return;
        const { disabled } = sheet;
        sheet.disabled = !disabled;
        sheet.disabled = disabled;
    });

    // --- Copying ---

    const clipboard = navigator.clipboard;
    if (!clipboard) return;
    const { writeText, readText } = Clipboard.prototype;
    const refusal = text => new DOMException(text, 'NotAllowedError');

    Clipboard.prototype.readText = async function () {
        const text = await readText.call(this);
        // The browser says nothing else if the person didn't paste.
        if (!text) throw refusal('Paste with Ctrl+V.');
        return text;
    };
    Clipboard.prototype.write = async function (items) {
        for (const item of items) {
            if (!item.types.includes('text/plain')) continue;
            const text = await (await item.getType('text/plain')).text();
            return writeText.call(this, text);
        }
        throw refusal('Only text can be copied.');
    };

    const selected = () => {
        const field = document.activeElement;
        if (field instanceof HTMLTextAreaElement || field instanceof HTMLInputElement) {
            return field.value.slice(field.selectionStart ?? 0, field.selectionEnd ?? 0);
        }
        return String(getSelection() ?? '');
    };
    const copy = () => {
        // The page can put something else there.
        const clipboardData = new DataTransfer();
        const event = new ClipboardEvent('copy', {
            clipboardData, bubbles: true, cancelable: true, composed: true,
        });
        const target = getSelection()?.anchorNode;
        const place = target instanceof Element ? target : target?.parentElement;
        (document.activeElement ?? place ?? document.body ?? document).dispatchEvent(event);
        const text = event.defaultPrevented ? clipboardData.getData('text/plain') : selected();
        if (!text) return false;
        writeText.call(clipboard, text);
        return true;
    };
    const isCopy = command => String(command).toLowerCase() === 'copy';
    if (!('execCommand' in Document.prototype)) {
        const methods = {
            execCommand(command) { return isCopy(command) && copy(); },
            queryCommandSupported(command) { return isCopy(command); },
            queryCommandEnabled(command) { return isCopy(command) && selected() !== ''; },
        };
        for (const [name, value] of Object.entries(methods)) {
            Object.defineProperty(Document.prototype, name, {
                value, writable: true, enumerable: true, configurable: true,
            });
        }
    }
})();
