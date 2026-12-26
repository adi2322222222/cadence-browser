// Hides what a style sheet can't find, such as "a box that has the word Advertisement in it". Gets
// the rules that belong to this page. The names in them come from uBlock Origin's documentation.
(rules => {
    'use strict';
    const NAMES = [
        'has', 'has-text', 'upward', 'nth-ancestor', 'matches-css', 'matches-css-before',
        'matches-css-after', 'matches-attr', 'matches-path', 'matches-media', 'min-text-length',
        'xpath', 'shadow', 'watch-attr', '-abp-has', '-abp-contains', 'contains', 'not',
    ];
    const isOurs = text => NAMES.some(name => name !== 'not' && text.includes(`:${name}(`));

    /// Where the bracket that opens at `start` closes.
    const closing = (text, start) => {
        let [depth, quote] = [0, ''];
        for (let i = start; i < text.length; i++) {
            const letter = text[i];
            if (letter === '\\') i++;
            else if (quote) quote = letter === quote ? '' : quote;
            else if (letter === '"' || letter === "'") quote = letter;
            else if (letter === '(' || letter === '[') depth++;
            else if ((letter === ')' || letter === ']') && --depth === 0) return i;
        }
        return -1;
    };

    /// The parts between the commas that are in no bracket.
    const parts = text => {
        const found = [];
        let start = 0;
        for (let i = 0; i < text.length; i++) {
            if (text[i] === '\\') i++;
            else if (text[i] === '(' || text[i] === '[') {
                const end = closing(text, i);
                if (end === -1) break;
                i = end;
            } else if (text[i] === ',') {
                found.push(text.slice(start, i).trim());
                start = i + 1;
            }
        }
        return [...found, text.slice(start).trim()];
    };

    /// Turns a selector into steps. Plain selectors and the names above follow each other.
    const compile = text => {
        const steps = [];
        let start = 0;
        for (let i = 0; i < text.length; i++) {
            if (text[i] === '\\') { i++; continue; }
            if (text[i] === '[') { i = closing(text, i); if (i === -1) return undefined; continue; }
            if (text[i] !== ':') continue;
            const [, name] = /^:([\w-]+)\(/.exec(text.slice(i)) ?? [];
            if (!name) continue;
            const open = i + name.length + 1;
            // A regular expression can have a bracket that never closes. It ends at the last slash.
            const expression = /^\(\s*\/(?:[^\\/\n]|\\.)+\/[gimsuy]*\s*\)/.exec(text.slice(open));
            const end = expression && name !== 'xpath' ? open + expression[0].length - 1
                : closing(text, open);
            if (end === -1) return undefined;
            const arg = text.slice(open + 1, end).trim();
            if (NAMES.includes(name) && (name !== 'not' || isOurs(arg))) {
                if (i > start) steps.push(['css', text.slice(start, i)]);
                const inner = ['has', '-abp-has', 'not'].includes(name);
                const value = inner ? parts(arg).map(compile) : arg;
                if (inner && value.includes(undefined)) return undefined;
                steps.push([name, value]);
                start = end + 1;
            }
            i = end;
        }
        if (start < text.length) steps.push(['css', text.slice(start)]);
        return steps;
    };

    const matcher = text => {
        const [, source, flags] = /^\/(.+)\/([gimsuy]*)$/s.exec(text) ?? [];
        const plain = text.replace(/^(["'])(.*)\1$/s, '$2');
        if (source === undefined) return other => other.includes(plain);
        const expression = new RegExp(source, flags.replace(/[gy]/g, ''));
        return other => expression.test(other);
    };

    /// Everything that a selector finds from here on. What is in front of it fits already.
    const onwards = (node, css) => {
        if (/^\s*>|^\s+[^+~>\s]/.test(css)) return node.querySelectorAll(`:scope${css}`);
        const { parentElement } = node;
        if (!parentElement) return document.querySelectorAll(`:root${css}`);
        const place = Array.prototype.indexOf.call(parentElement.children, node) + 1;
        return parentElement.querySelectorAll(`:scope > :nth-child(${place})${css}`);
    };

    const styles = (node, arg, pseudo) => {
        const [, name, value] = /^([\w-]+)\s*:\s*(.*)$/s.exec(arg) ?? [];
        return Boolean(name)
            && matcher(value.startsWith('/') ? value : `/^${value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$/`)(
                getComputedStyle(node, pseudo).getPropertyValue(name));
    };

    const STEPS = {
        'css': (node, css) => onwards(node, css),
        'has': (node, inner) => inner.some(steps => inside(node, steps).size > 0) ? [node] : [],
        'not': (node, inner) =>
            inner.some(steps => run([node], steps.map(asFilter)).size > 0) ? [] : [node],
        'has-text': (node, text) => matcher(text)(node.textContent) ? [node] : [],
        'min-text-length': (node, length) => node.textContent.length >= Number(length) ? [node] : [],
        'upward': (node, arg) => {
            let up = /^\d+$/.test(arg) ? node : node.parentElement?.closest(arg);
            for (let i = Number(arg) || 0; i > 0 && up; i--) up = up.parentElement;
            return up && up !== document.documentElement ? [up] : [];
        },
        'matches-css': (node, arg) => styles(node, arg) ? [node] : [],
        'matches-css-before': (node, arg) => styles(node, arg, '::before') ? [node] : [],
        'matches-css-after': (node, arg) => styles(node, arg, '::after') ? [node] : [],
        'matches-attr': (node, arg) => {
            const [name, value] = arg.split(/=(.*)/s).map(text => text.trim());
            const [isName, isValue] = [name, value ?? ''].map(text => text.replace(/^"(.*)"$/s, '$1'))
                .map(matcher);
            const names = name.includes('/') ? node.getAttributeNames().filter(isName)
                : [name.replace(/^"(.*)"$/, '$1')].filter(name => node.hasAttribute(name));
            return names.some(name => isValue(node.getAttribute(name))) ? [node] : [];
        },
        'matches-path': (node, text) => matcher(text)(location.pathname + location.search) ? [node] : [],
        'matches-media': (node, text) => matchMedia(text).matches ? [node] : [],
        'xpath': (node, text) => {
            const found = document.evaluate(text, node, null, XPathResult.ORDERED_NODE_ITERATOR_TYPE, null);
            const nodes = [];
            for (let next = found.iterateNext(); next; next = found.iterateNext()) {
                if (next instanceof Element) nodes.push(next);
            }
            return nodes;
        },
        'shadow': (node, css) => node.shadowRoot?.querySelectorAll(css) ?? [],
        'watch-attr': node => [node],
    };
    STEPS['-abp-has'] = STEPS['has'];
    STEPS['-abp-contains'] = STEPS['contains'] = STEPS['has-text'];
    STEPS['nth-ancestor'] = STEPS['upward'];

    const asFilter = ([name, arg]) => name === 'css' ? ['only', arg] : [name, arg];
    STEPS['only'] = (node, css) => node.matches(css) ? [node] : [];

    const run = (nodes, steps) => steps.reduce(
        (nodes, [name, arg]) => new Set([...nodes].flatMap(node => [...STEPS[name](node, arg)])),
        new Set(nodes),
    );

    /// What the steps find inside a node, such as in `:has(> a)`.
    const inside = (node, [first, ...rest]) => {
        if (first[0] !== 'css') return run(node.querySelectorAll('*'), [first, ...rest]);
        const css = /^\s*[>+~]/.test(first[1]) ? first[1] : ` ${first[1]}`;
        return run(onwards(node, css), rest);
    };

    const everywhere = ([first, ...rest]) => first[0] === 'css'
        ? run(document.querySelectorAll(first[1]), rest)
        : run(document.querySelectorAll('*'), [first, ...rest]);

    const done = new WeakMap();
    const ACTIONS = {
        remove: node => node.remove(),
        'remove-attr': (node, name) => node.removeAttribute(name),
        'remove-class': (node, name) => node.classList.remove(name),
        style: (node, style) => {
            if (done.get(node) === style) return;
            done.set(node, style);
            node.setAttribute('style', `${node.getAttribute('style') ?? ''}; ${style}`);
        },
        hide: node => node.style.setProperty('display', 'none', 'important'),
    };

    const ready = rules
        .flatMap(({ selector, action = 'hide', arg }) => parts(selector).map(part =>
            ({ steps: compile(part), action, arg, hidden: new Set() })))
        .filter(({ steps, action }) => steps?.length && ACTIONS[action]);

    const look = () => {
        for (const rule of [...ready]) {
            let found;
            try {
                found = everywhere(rule.steps);
            } catch {
                // Servo doesn't know a part of this selector.
                ready.splice(ready.indexOf(rule), 1);
                continue;
            }
            for (const node of found) ACTIONS[rule.action](node, rule.arg);
            if (rule.action !== 'hide') continue;
            // What doesn't fit any more comes back.
            for (const node of rule.hidden) if (!found.has(node)) node.style.removeProperty('display');
            rule.hidden = found;
        }
    };

    // After a change of the page, but never so often that looking takes more than a tenth of the time.
    let isPlanned = false;
    let rest = 0;
    const plan = () => {
        if (isPlanned) return;
        isPlanned = true;
        setTimeout(() => {
            isPlanned = false;
            const start = performance.now();
            look();
            rest = Math.min((performance.now() - start) * 10, 3000);
        }, rest);
    };
    new MutationObserver(plan).observe(document, {
        childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'id', 'href', 'src'],
    });
    document.addEventListener('DOMContentLoaded', plan);
})
