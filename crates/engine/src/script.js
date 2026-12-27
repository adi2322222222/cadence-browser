// Runs the script of an agent and turns what it returns into text. `script.rs` puts the code behind
// this and asks for the answer afterwards, because the browser can't wait for a promise.
//
// The page can change all of this, just as it can change what is on it.
(run => {
    const MOST_LETTERS = 8000000, MOST_PARTS = 300000, DEEPEST = 12, MOST_TAG = 300;
    const { elements } = window[Symbol.for('hedgewren')] ?? {};
    let answer = ['waiting'];

    // The element that `read_page` gave this reference.
    const ref = name => {
        const element = elements?.get(Number(String(name).trim().replace(/^e/, '')))?.deref();
        if (!element?.isConnected) throw new Error(`${name} is not in this page. Use read_page first.`);
        return element;
    };

    const tagOf = element => {
        const tag = element.cloneNode(false).outerHTML ?? `<${element.localName}>`;
        const text = (element.textContent ?? '').replace(/\s+/g, ' ').trim();
        const whole = text ? tag.replace(/(<\/[^<]*>)?$/, end => text.slice(0, MOST_TAG) + end) : tag;
        return whole.length > MOST_TAG ? `${whole.slice(0, MOST_TAG)}...` : whole;
    };

    // The value in a form that JSON can hold, whatever it is.
    let parts = 0, letters = 0;
    const plain = (value, around) => {
        if (++parts > MOST_PARTS || letters > MOST_LETTERS) return '[cut off here]';
        const type = typeof value;
        if (type === 'string') {
            letters += value.length;
            return value.length > MOST_LETTERS ? `${value.slice(0, MOST_LETTERS)}...` : value;
        }
        if (value === null || type === 'boolean' || type === 'undefined') return value;
        if (type === 'number') return Number.isFinite(value) ? value : String(value);
        if (type === 'function') return `[function ${value.name}]`;
        if (type !== 'object') return String(value);
        if (around.includes(value)) return '[the same again]';
        if (around.length > DEEPEST) return '[too deep]';
        const inside = [...around, value], next = part => plain(part, inside);
        if (value instanceof Element) return tagOf(value);
        if (value instanceof Document) return `[document ${value.URL}]`;
        if (value instanceof Node) return value.nodeValue ?? `[${value.nodeName}]`;
        if (value === value.window) return '[window]';
        if (value instanceof Error || value instanceof DOMException)
            return `${value.name}: ${value.message}`;
        if (value instanceof RegExp || value instanceof URL || value === location) return String(value);
        if (value instanceof Response)
            return `[answer ${value.status} from ${value.url}. Use await answer.text() or .json()]`;
        if (value instanceof Promise) return '[promise. Use await]';
        if (value instanceof ArrayBuffer) return `[${value.byteLength} bytes]`;
        if (value instanceof Blob) return `[${value.size} bytes, ${value.type}]`;
        if (value instanceof Map) return next([...value]);
        if (value instanceof Set) return next([...value]);
        if (Array.isArray(value) || ArrayBuffer.isView(value) || value instanceof NodeList
            || value instanceof HTMLCollection) return Array.from(value, part => next(part) ?? null);
        if (typeof value.toJSON === 'function') return next(value.toJSON());
        const entries = Object.entries(value);
        const kind = Object.prototype.toString.call(value).slice(8, -1);
        if (!entries.length && kind !== 'Object') return `[${kind}]`;
        return Object.fromEntries(entries.map(([name, part]) => {
            letters += name.length;
            return [name, next(part)];
        }));
    };

    // JSON with one line for each part, which is easier to read and still short.
    const written = value => {
        const short = JSON.stringify(value);
        if (value === null || typeof value !== 'object' || short.length < 100) return short;
        const lines = Array.isArray(value) ? value.map(part => JSON.stringify(part))
            : Object.entries(value).filter(([, part]) => part !== undefined)
                .map(([name, part]) => `${JSON.stringify(name)}: ${JSON.stringify(part)}`);
        const [open, close] = Array.isArray(value) ? '[]' : '{}';
        return `${open}\n${lines.join(',\n')}\n${close}`;
    };

    // Errors of this script have its name, and those of the page have the name of the page.
    const own = new Error().fileName;
    const lineOf = error => {
        if (error?.fileName === own && error.lineNumber) return error.lineNumber;
        for (const place of String(error?.stack ?? '').split('\n')) {
            const found = /^[^@]*@(.*?):(\d+):\d+$/.exec(place);
            if (found?.[1] === own) return Number(found[2]);
        }
        return 0;
    };

    (async () => {
        try {
            let value = await run(ref);
            if (typeof value === 'function') value = await value(ref);
            const known = plain(value, []);
            if (value === undefined) answer = ['nothing'];
            // An element or a date too.
            else if (typeof known === 'string') answer = ['text', known];
            else answer = ['json', written(known)];
        } catch (error) {
            const what = error instanceof Error || error instanceof DOMException
                ? `${error.name}: ${error.message}` : `The script threw ${String(error)}`;
            answer = ['error', what.slice(0, MOST_TAG * 10), lineOf(error)];
        }
    })();
    return () => answer;
})
