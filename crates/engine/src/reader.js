// Turns a page into text that an agent can read and use. `reader.rs` calls the functions at the end.
//
// This runs inside the page, so the page can change what it answers. It learns nothing from this
// that it doesn't know already, and the browser treats every answer like any other text of a website.
(() => {
    const MOST_LETTERS = 600000, MOST_NAME = 300, MOST_VALUE = 500, MOST_OPTIONS = 30;
    const MOST_LABELS = 400, MOST_TIME = 200;
    // Whatever is harder to see than this counts as invisible.
    const FAINT = 0.05;
    const CONTROLS = 'a[href], button, input, select, textarea, summary, [onclick], '
        + '[contenteditable=""], [contenteditable=true], [role=button], [role=link], '
        + '[role=checkbox], [role=radio], [role=switch], [role=tab], [role=menuitem], '
        + '[role=menuitemcheckbox], [role=menuitemradio], [role=option], [role=combobox], '
        + '[role=textbox], [role=searchbox], [role=slider], [role=spinbutton], [role=treeitem]';
    // What a label can belong to.
    const LABELLED = 'button, input:not([type=hidden]), select, textarea';
    const ROLES = ['button', 'link', 'checkbox', 'radio', 'switch', 'tab', 'menuitem',
        'menuitemcheckbox', 'menuitemradio', 'option', 'combobox', 'textbox', 'searchbox',
        'slider', 'spinbutton', 'treeitem'];
    const BUTTONS = ['button', 'submit', 'reset', 'image'];
    // Typing letter by letter doesn't work in these.
    const PICKERS = ['color', 'date', 'datetime-local', 'month', 'range', 'time', 'week'];
    // What they take instead. An agent learns it here and not from the tool, because it would write
    // every date like this then, also where a page wants something else.
    const FORMS = { color: '#3366ff', date: '2026-12-31', 'datetime-local': '2026-12-31T13:45',
        month: '2026-12', time: '13:45', week: '2026-W52' };

    // The numbers of the elements stay with the page for as long as it exists.
    const KEY = Symbol.for('hedgewren');
    if (!window[KEY]) Object.defineProperty(window, KEY,
        { value: { elements: new Map(), numbers: new WeakMap(), wanted: '', last: '',
            buttons: [], places: new WeakMap() } });
    const { elements, numbers, buttons, places } = window[KEY];

    const plain = text => (text ?? '').slice(0, 20 * MOST_VALUE).replace(/\s+/g, ' ').trim();
    const short = (text, most) => text.length > most ? `${text.slice(0, most)}...` : text;
    // Every property of a style costs the engine a calculation, each time that someone asks. So this
    // asks only once.
    class Style {
        constructor(all) { this.all = all; }
    }
    for (const name of ['cursor', 'display', 'opacity', 'overflow', 'position', 'visibility',
        'whiteSpace']) {
        Object.defineProperty(Style.prototype, name, {
            get() {
                const value = this.all[name];
                Object.defineProperty(this, name, { value });
                return value;
            },
        });
    }
    const styles = new Map();
    const styleOf = element => {
        if (!styles.has(element)) {
            const { defaultView } = element.ownerDocument;
            styles.set(element, new Style(defaultView.getComputedStyle(element)));
        }
        return styles.get(element);
    };
    // The parts of an element that can show. If a box is folded up, that is only its title, and the
    // engine would work out the style of everything else in it.
    const partsOf = element => element.localName === 'details' && !element.open
        ? [...element.children].filter(child => child.localName === 'summary').slice(0, 1)
        : (element.shadowRoot ?? element).childNodes;
    const isControl = element => element.matches(CONTROLS) && element.type !== 'hidden';
    const isField = element => ['select', 'textarea'].includes(element.localName)
        || element.localName === 'input' && !BUTTONS.includes(element.type);
    const isEditable = element => element.isContentEditable
        || ['', 'true'].includes(element.getAttribute('contenteditable'));

    // How much of an element shines through everything around it.
    const opacityOf = element => {
        let opacity = 1;
        for (let node = element; node;) {
            opacity *= styleOf(node).opacity;
            node = node.parentElement ?? node.getRootNode().host
                ?? node.ownerDocument.defaultView.frameElement;
        }
        return opacity;
    };

    // Whether an element is somewhere where nobody finds it, as text only for screen readers often is.
    const isAway = (element, style) => {
        if (!['absolute', 'fixed'].includes(style.position)) return false;
        const { left, top, right, bottom } = element.getBoundingClientRect();
        const { scrollX, scrollY } = element.ownerDocument.defaultView;
        const width = right - left, height = bottom - top;
        return width <= 1 && height <= 1 && style.overflow !== 'visible'
            || width > 0 && height > 0 && (right + scrollX <= 0 || bottom + scrollY <= 0);
    };

    // The text of an element in one line, without the parts that a person can't see. Whether the
    // element itself is too faint doesn't matter here.
    const textIn = (element, forScreenReaders) => {
        let text = '';
        const look = (node, opacity, isVisible) => {
            if (text.length > 4 * MOST_NAME) return;
            if (node.nodeType === 3 && isVisible) text += node.data.slice(0, 4 * MOST_NAME);
            if (node.nodeType !== 1 || ['script', 'style'].includes(node.localName)) return;
            // What is in a field says nothing about its label.
            if (node !== element && ['select', 'textarea'].includes(node.localName)) return;
            const style = styleOf(node), { display } = style;
            if (node !== element) opacity *= style.opacity;
            if (display === 'none' || opacity < FAINT) return;
            if (!forScreenReaders && node !== element && isAway(node, style)) return;
            const isApart = !['inline', 'contents'].includes(display) || node.localName === 'br';
            if (isApart) text += ' ';
            for (const child of partsOf(node))
                look(child, opacity, style.visibility === 'visible');
            if (isApart) text += ' ';
        };
        look(element, 1, true);
        return text;
    };

    // The labels of all fields, looked up once. `element.labels` goes through the whole page for
    // every label, every time, which takes minutes on a page with hundreds of them.
    const labelled = new Map();
    const labelsOf = element => {
        const root = element.getRootNode();
        if (!labelled.has(root)) {
            const fields = new Map();
            for (const label of root.querySelectorAll('label')) {
                const field = label.hasAttribute('for')
                    ? root.getElementById?.(label.htmlFor)
                    : label.querySelector(LABELLED);
                if (!field?.matches(LABELLED)) continue;
                if (!fields.has(field)) fields.set(field, []);
                fields.get(field).push(label);
            }
            labelled.set(root, fields);
        }
        return labelled.get(root).get(element) ?? [];
    };

    const nameOf = element => {
        const { localName } = element;
        const names = [];
        // What a person sees comes first. A website could describe a button as something else.
        if (!isField(element) && localName !== 'input') names.push(textIn(element));
        if (localName === 'input' && !isField(element)) names.push(element.value);
        for (const label of labelsOf(element))
            if (opacityOf(label) >= FAINT) names.push(textIn(label));
        names.push(element.getAttribute('aria-label'));
        for (const id of (element.getAttribute('aria-labelledby') ?? '').split(/\s+/))
            if (id) names.push(element.getRootNode().getElementById?.(id)?.textContent);
        names.push(element.getAttribute('placeholder'), element.title,
            element.getAttribute('alt'));
        for (const image of element.querySelectorAll('img[alt], svg title'))
            names.push(image.alt ?? image.textContent);
        if (!isField(element)) names.push(textIn(element, true));
        names.push(isField(element) ? element.name : '');
        return short(names.map(plain).find(name => name) ?? '', MOST_NAME);
    };

    const kindOf = element => {
        const { localName, type } = element;
        const role = element.getAttribute('role');
        if (localName === 'select') return 'menu';
        if (localName === 'textarea') return 'text field';
        if (localName === 'input') {
            if (BUTTONS.includes(type)) return 'button';
            if (['checkbox', 'radio'].includes(type)) return type;
            return `${type || 'text'} field`;
        }
        if (ROLES.includes(role)) return role;
        if (localName === 'a' && element.hasAttribute('href')) return 'link';
        if (['button', 'summary'].includes(localName)) return 'button';
        if (localName === 'canvas') return 'drawing';
        if (['img', 'svg'].includes(localName)) return 'image';
        return isEditable(element) ? 'text field' : 'clickable';
    };

    // Options that look the same also show their value, so that an agent can tell them apart.
    const optionsOf = menu => {
        const options = [...menu.options], values = new Map();
        const labels = options.map(option => plain(option.label || option.text));
        labels.forEach((label, index) =>
            values.set(label, (values.get(label) ?? new Set()).add(options[index].value)));
        return labels.map((label, index) => values.get(label).size > 1
            ? `${label} (${short(plain(options[index].value), 40)})` : label);
    };
    // A group of fields or options can be disabled too.
    const isDisabled = element => element.disabled || element.matches(':disabled')
        || element.localName === 'option' && element.closest('optgroup')?.disabled;

    const describe = (element, number, withAddresses, hasInner) => {
        const kind = kindOf(element), { localName, type } = element;
        let text = `[e${number} ${kind}`;
        const name = hasInner ? '' : nameOf(element);
        if (name) text += `: ${name}`;
        if (localName === 'select') {
            const options = optionsOf(element);
            const chosen = options.filter((_, index) => element.options[index].selected);
            text += ` = "${chosen.join('", "')}"; options: `
                + options.slice(0, MOST_OPTIONS).map(option => short(option, 80)).join(' / ');
            if (options.length > MOST_OPTIONS)
                text += ` and ${options.length - MOST_OPTIONS} more`;
            if (element.multiple) text += '; several allowed';
        } else if (type === 'password') {
            // Passwords stay in the page.
            text += element.value ? ', filled in' : ', empty';
        } else if (kind.endsWith(' field') && element.value !== undefined) {
            text += ` = "${short(plain(element.value), MOST_VALUE)}"`;
            if (localName === 'input' && FORMS[type]) text += `, takes ${FORMS[type]}`;
        }
        const is = name => element.getAttribute(`aria-${name}`) === 'true';
        if (element.checked || is('checked')) text += ', checked';
        if (is('selected') || (element.getAttribute('aria-current') ?? 'false') !== 'false')
            text += ', selected';
        if (element.hasAttribute('aria-expanded')) text += is('expanded') ? ', open' : ', closed';
        if (localName === 'summary') text += element.parentElement?.open ? ', open' : ', closed';
        if (element.required) text += ', required';
        if (isDisabled(element) || is('disabled')) text += ', disabled';
        if (element.getAttribute('draggable') === 'true') text += ', draggable';
        if (withAddresses && localName === 'a') text += ` -> ${short(element.href, 500)}`;
        return `${text}]`;
    };

    const read = (next, withAddresses) => {
        const lines = [], shown = new Map();
        let line = '', start = '', letters = 0, isPlain = false, isApart = false;
        let isInCell = false, isCut = false;

        const numberOf = element => {
            if (!numbers.has(element)) {
                numbers.set(element, next);
                elements.set(next++, new WeakRef(element));
            }
            return numbers.get(element);
        };
        const end = () => {
            if (isInCell) {
                if (line && !line.endsWith(' ')) line += ' ';
                return;
            }
            const text = line.trimEnd();
            if (/[^\s|]/.test(text)) {
                lines.push(start + text);
                letters += start.length + text.length + 1;
                start = '';
            }
            line = '';
        };
        const isFull = () => isCut || letters + line.length > MOST_LETTERS;
        const say = text => {
            // One piece of text alone could be endless.
            const room = MOST_LETTERS - letters - line.length;
            if (text.length > room) {
                text = text.slice(0, Math.max(room, 0));
                isCut = true;
            }
            // Something in brackets came before.
            if (isApart && line && !/^[\s.,;:!?)]/.test(text)) line += ' ';
            isApart = false;
            if (isPlain) {
                const [first, ...others] = text.split('\n');
                line += first;
                for (const other of others) {
                    end();
                    line = isInCell ? line + other : other;
                }
                return;
            }
            text = text.replace(/\s+/g, ' ');
            line += /^$|\s$/.test(line) ? text.trimStart() : text;
        };
        const sayApart = text => {
            if (!/^$|[\s(]$/.test(line)) line += ' ';
            line += text;
            isApart = true;
        };
        // What someone can pick up on this page, and where it probably belongs. Many pages don't say
        // where they take it, but then a place looks like the one where it is now.
        const likeOf = element => `${element.localName}.${element.className}`;
        const columns = new Set([...document.querySelectorAll('[draggable=true]')]
            .map(({ parentElement: around }) => around?.className ? likeOf(around) : ''));
        const dragPartOf = element => {
            if (!columns.size) return '';
            if (element.getAttribute('draggable') === 'true') return 'draggable';
            const isPlace = element.ondrop || element.ondragover || columns.has(likeOf(element));
            return isPlace ? 'place to drop' : '';
        };
        // Whether there is a place on the page where this text shows up.
        const isShown = element => {
            if (!shown.has(element)) {
                const { display, visibility } = styleOf(element);
                shown.set(element, visibility === 'visible'
                    && (display === 'contents' || element.getClientRects().length > 0));
            }
            return shown.get(element);
        };

        const children = (node, cursor, around) => {
            const inner = node.localName === 'slot' ? node.assignedNodes() : [];
            for (const child of inner.length ? inner : partsOf(node))
                look(child, cursor, around);
        };

        // `around` is the opacity of everything around the node.
        const look = (node, cursor, around) => {
            if (isFull()) return;
            if (node.nodeType === 3) {
                const parent = node.parentElement ?? node.parentNode.host;
                if (/\S/.test(node.data) ? isShown(parent) : line) say(node.data);
                return;
            }
            if (node.nodeType !== 1) return;
            const { localName } = node;
            if (['script', 'style', 'noscript', 'template', 'object'].includes(localName)) return;
            if (localName === 'br') return end();
            const style = styleOf(node);
            if (style.display === 'none') return;

            const control = isControl(node);
            const points = style.cursor === 'pointer' && cursor !== 'pointer'
                && !['label', 'body', 'html'].includes(localName);
            if (!control && isAway(node, style)) return;

            const isInline = style.display.startsWith('inline') || style.display === 'contents';
            const isCell = style.display === 'table-cell';
            if (!isInline && !isCell) end();
            if (/^h[1-6]$/.test(localName)) start = `${'#'.repeat(localName[1])} `;
            else if (localName === 'li' && !start) start = '- ';

            // Pages often draw a field themselves and put the real one above it, where nobody sees
            // it. So these can be used, but the agent learns about it. Everything else that nobody
            // sees is only text.
            const isInput = control && isField(node);
            const opacity = around * style.opacity, isFaint = opacity < FAINT;
            const isInvisible = isFaint && around >= FAINT && !isInput && plain(textIn(node));
            // The cells of a table go into one line, unless the table is only there for the layout.
            const wasInCell = isInCell;
            isInCell ||= isCell && node.textContent.length < 500
                && !node.querySelector('table, ul, ol, form, pre, h1, h2, h3, p + p');
            const isBox = isInput && ['checkbox', 'radio'].includes(node.type);
            // A line for every field, so that a change in one shows only that one again.
            if (isBox) end();
            if (isInvisible) sayApart('[invisible:');

            if ((control || points && isShown(node)) && (!isFaint || isInput)) {
                const hasInner = [...node.querySelectorAll(CONTROLS)].some(isControl)
                    && !['select', 'button'].includes(localName);
                const name = hasInner || control || nameOf(node);
                const labels = labelsOf(node).filter(isShown);
                const isSeen = style.visibility === 'visible' && (isShown(node) || labels.length);
                if (name && isSeen) {
                    const text = describe(node, numberOf(node), withAddresses, hasInner);
                    const isHidden = isFaint && !labels.some(label => opacityOf(label) >= FAINT);
                    sayApart(isHidden ? `${text.slice(0, -1)}, invisible]` : text);
                }
                if (hasInner || !isSeen) children(node, style.cursor, opacity);
            } else if (localName === 'iframe' || localName === 'frame') {
                const { width, height } = node.getBoundingClientRect();
                if (width > 20 && height > 20 && isShown(node)) {
                    end();
                    let page = null;
                    try { page = node.contentDocument; } catch { }
                    if (page?.body) {
                        look(page.body, '', opacity);
                    } else {
                        // Frames of ads have addresses that are longer than everything else here.
                        const isShort = node.src.length <= (withAddresses ? 2000 : 200);
                        const address = isShort && /^https?:/.test(node.src) ? node.src : '';
                        line += '[frame of another website'
                            + `${node.title ? `: ${short(plain(node.title), 100)}` : ''}`
                            + `${address ? ` -> ${address}` : ''}]`;
                    }
                    end();
                }
            } else if (localName === 'img' || localName === 'svg' || localName === 'canvas') {
                const name = plain(node.getAttribute('alt') ?? node.getAttribute('aria-label'));
                const { width, height } = node.getBoundingClientRect();
                const isAsLargeAs = (across, down) => width >= across && height >= down;
                // An agent may want to look at a chart, so that has a number too. Small pictures and
                // large ones without a name are mostly there for the looks.
                const isWorthALook = isAsLargeAs(150, 100);
                if ((name || localName === 'canvas' || isAsLargeAs(300, 200)) && isShown(node)) {
                    const number = isWorthALook ? `e${numberOf(node)} ` : '';
                    const about = name ? `: ${short(name, MOST_NAME)}` : '';
                    sayApart(`[${number}${kindOf(node)}${about}]`);
                }
            } else {
                const before = isPlain;
                isPlain = style.whiteSpace.startsWith('pre') && style.whiteSpace !== 'pre-line';
                if (isPlain && !before && !isInline) end();
                const part = dragPartOf(node);
                if (part && isShown(node)) sayApart(`[e${numberOf(node)} ${part}]`);
                children(node, style.cursor, opacity);
                if (isPlain && !before && !isInline) end();
                isPlain = before;
            }

            if (isInvisible) line += ']';
            if (isInput && !isBox) end();
            isInCell = wasInCell;
            if (isCell) say(' | ');
            else if (!isInline) end();
            if (!isInline && lines.length && !line) start = '';
        };

        if (document.body) look(document.body, '', 1);
        const isAll = !isFull();
        end();
        if (!isAll) lines.push('[The page goes on, but this is all Hedgewren reads.]');
        return [next, lines.join('\n')];
    };

    // The page as it is now, in the form of a file. `crates/reader` reads it as it reads the files of
    // pages that never open. What nobody can see isn't in there.
    const file = () => {
        const MOST_FILE = 3000000, MOST_VALUE = 2000, MOST_BUTTONS = 10000;
        const SILENT = ['audio', 'canvas', 'embed', 'head', 'math', 'noscript', 'object', 'script',
            'style', 'svg', 'template', 'video'];
        const EMPTY = ['br', 'hr', 'img', 'input', 'wbr'];
        const KEPT = ['alt', 'aria-current', 'aria-disabled', 'aria-label', 'class', 'colspan',
            'content', 'data-src', 'datetime', 'disabled', 'href', 'id', 'itemprop', 'itemscope',
            'itemtype', 'rel', 'role', 'rowspan', 'src', 'srcset', 'title'];
        // Elements that stand in a line with others, unless their style says something else.
        const INLINE = /-|^(a|abbr|b|button|cite|code|data|em|i|label|mark|q|s|small|span|strong|time|u)$/;
        let text = '';
        const escaped = value => value.replace(/[&<>"]/g, sign => `&#${sign.charCodeAt()};`);
        const look = (node, opacity, isFolded) => {
            if (text.length > MOST_FILE) return;
            if (node.nodeType === 3) {
                const parent = node.parentElement ?? node.parentNode.host;
                if (isFolded || !/\S/.test(node.data) || styleOf(parent).visibility === 'visible')
                    text += escaped(node.data.slice(0, MOST_FILE - text.length));
                return;
            }
            const { localName } = node;
            if (node.nodeType !== 1 || SILENT.includes(localName)) return;
            let style = '';
            // The engine takes long to work out how something looks that is folded up.
            if (!isFolded) {
                const own = styleOf(node);
                if (own.display === 'none') return;
                opacity *= own.opacity;
                if (opacity < FAINT || isAway(node, own)) return;
                const isApart = !own.display.startsWith('inline') && own.display !== 'contents';
                if (isApart && INLINE.test(localName)) style = ' style="display:block"';
            }
            if (localName === 'iframe') {
                let page = null;
                try { page = node.contentDocument; } catch { }
                if (page?.body) look(page.body, opacity, isFolded);
                return;
            }
            const name = localName === 'body' ? 'div' : localName;
            text += `<${name}${style}`;
            for (const key of KEPT) {
                const value = node.getAttribute(key);
                if (value !== null) text += ` ${key}="${escaped(value.slice(0, MOST_VALUE))}"`;
            }
            // What `press` can press. A page can make a button out of anything.
            const isInput = localName === 'input' && BUTTONS.includes(node.type);
            if (isInput) text += ` type="${node.type}" value="${escaped(short(node.value, MOST_NAME))}"`;
            const isPlace = localName === 'a'
                && !/^\s*(#|javascript:|$)/i.test(node.getAttribute('href') ?? '');
            if (isInput || localName === 'button' || localName === 'a' && !isPlace
                || node.getAttribute('role') === 'button') {
                if (!places.has(node) && buttons.length < MOST_BUTTONS)
                    places.set(node, buttons.push(new WeakRef(node)) - 1);
                if (places.has(node)) text += ` data-button="${places.get(node)}"`;
            }
            text += '>';
            if (EMPTY.includes(localName)) return;
            isFolded ||= localName === 'details' && !node.open;
            const inner = localName === 'slot' ? node.assignedNodes() : [];
            for (const child of inner.length ? inner : (node.shadowRoot ?? node).childNodes)
                look(child, opacity, isFolded);
            text += `</${name}>`;
        };
        const next = document.head?.querySelector('link[rel~=next][href]');
        if (next) text += `<link rel="next" href="${escaped(next.getAttribute('href'))}">`;
        if (document.body) look(document.body, 1, false);
        return [`<base href="${escaped(document.baseURI)}"><title>${escaped(document.title)}</title>`
            + text];
    };

    const find = number => {
        const element = elements.get(number)?.deref();
        return element?.isConnected && element.ownerDocument.defaultView ? element : null;
    };

    // How far the frames around an element move it in the window.
    const offset = element => {
        const frame = element.ownerDocument.defaultView.frameElement;
        if (!frame) return [0, 0];
        const { left, top } = frame.getBoundingClientRect(), [x, y] = offset(frame);
        return [left + frame.clientLeft + x, top + frame.clientTop + y];
    };
    const topmost = (root, x, y) => {
        const hit = root.elementFromPoint(x, y);
        const inner = hit?.shadowRoot && topmost(hit.shadowRoot, x, y);
        return inner && inner !== hit ? inner : hit;
    };
    // What a click hits instead of the frame that shows this place, or `null` if it hits that. A
    // frame can also be out of sight itself, and then it is `false`.
    const overFrame = (page, x, y) => {
        const frame = page.defaultView.frameElement;
        if (!frame) return null;
        const { left, top } = frame.getBoundingClientRect(), outer = frame.ownerDocument;
        const [outerX, outerY] = [left + frame.clientLeft + x, top + frame.clientTop + y];
        const hit = topmost(outer, outerX, outerY);
        return hit === frame ? overFrame(outer, outerX, outerY) : hit ?? false;
    };
    const isPartOf = (inner, outer) => {
        for (let node = inner; node; node = node.parentNode ?? node.host)
            if (node === outer) return true;
        return false;
    };

    // Says where to click, after scrolling there if necessary.
    const locate = (number, scrolls) => {
        const element = find(number);
        if (!element) return ['gone'];
        if (isDisabled(element)) return ['disabled'];
        const seen = [element, ...labelsOf(element)].find(other =>
            [...other.getClientRects()].some(({ width, height }) => width > 0 && height > 0));
        if (!seen || !isField(element) && opacityOf(element) < FAINT) return ['hidden'];
        const place = placeOf(seen);
        if (place[0] === 'ok' || !scrolls) return place;
        for (let outer = seen; outer; outer = outer.ownerDocument.defaultView.frameElement)
            outer.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
        const next = placeOf(seen);
        return next[0] === 'ok' ? [...next, 'scrolled'] : next;
    };

    // Where a click hits an element. Only what is in sight counts.
    const placeOf = seen => {
        const { ownerDocument: page } = seen, { innerWidth, innerHeight } = page.defaultView;
        const [moveX, moveY] = offset(seen);
        let covered = null;
        for (const { left, top, right, bottom } of [...seen.getClientRects()].slice(0, 10)) {
            const from = [Math.max(left, 0), Math.max(top, 0)];
            const to = [Math.min(right, innerWidth), Math.min(bottom, innerHeight)];
            if (from[0] >= to[0] || from[1] >= to[1]) continue;
            for (const [across, down] of [[0.5, 0.5], [0.2, 0.5], [0.8, 0.5], [0.5, 0.2], [0.5, 0.8]]) {
                const x = from[0] + (to[0] - from[0]) * across;
                const y = from[1] + (to[1] - from[1]) * down;
                let hit = topmost(page, x, y);
                if (hit && (isPartOf(hit, seen) || isPartOf(seen, hit))) {
                    hit = overFrame(page, x, y);
                    if (hit === null) return ['ok', x + moveX, y + moveY];
                }
                covered ??= hit || null;
            }
        }
        if (!covered) return ['out of sight'];
        for (let node = covered; node; node = node.parentElement)
            if (numbers.has(node)) return ['covered', `[e${numbers.get(node)} ${kindOf(node)}]`];
        return ['covered', `"${short(plain(textIn(covered)), 100)}"`];
    };

    // Presses a button that `file` found. This is not a click of a person, so the page can't open
    // windows with it.
    const press = number => {
        const element = buttons[number]?.deref();
        if (!element?.isConnected) return ['gone'];
        if (isDisabled(element)) return ['disabled'];
        // Whatever sends data away is no button that only shows more.
        const { form, type } = element;
        if (form && ['image', 'submit'].includes(type) && form.method !== 'get') return ['refused'];
        element.scrollIntoView({ block: 'center', behavior: 'instant' });
        element.click();
        return ['ok'];
    };

    const scrollTo = number => {
        const element = find(number);
        if (!element) return ['gone'];
        element.scrollIntoView({ block: 'center', behavior: 'instant' });
        return ['ok'];
    };

    const change = (element, property, value) => {
        // Libraries such as React replace the setter of a field, and then miss the change.
        const { prototype } = element.ownerDocument.defaultView[element.constructor.name] ?? {};
        const setter = prototype && Object.getOwnPropertyDescriptor(prototype, property)?.set;
        if (setter) setter.call(element, value); else element[property] = value;
        const { Event } = element.ownerDocument.defaultView;
        element.dispatchEvent(new Event('input', { bubbles: true }));
        element.dispatchEvent(new Event('change', { bubbles: true }));
    };

    // Gets a field ready for typing. Says if there is nothing left to type.
    const prepare = (number, text, appends) => {
        const element = find(number);
        if (!element) return ['gone'];
        const { localName, type } = element;
        const isInput = localName === 'input' && !BUTTONS.includes(type)
            && !['checkbox', 'radio', 'file'].includes(type);
        if (!isInput && localName !== 'textarea') return ['no field', kindOf(element)];
        if (isDisabled(element) || element.readOnly) return ['disabled'];
        if (PICKERS.includes(type)) {
            change(element, 'value', text);
            return element.value ? ['done'] : ['refused'];
        }
        window[KEY].wanted = (appends ? element.value : '') + text.replaceAll('\r', '');
        window[KEY].last = null;
        element.focus();
        if (appends) {
            const { length } = element.value;
            try { element.setSelectionRange(length, length); } catch { }
        } else {
            element.select();
        }
        return ['ready', localName];
    };

    // Says whether a field has what `prepare` got ready for, or whether it still changes. The text
    // itself stays in the page, because it could be a password or endless.
    const valueOf = number => {
        const element = find(number);
        if (!element) return ['gone'];
        const { value } = element, state = window[KEY];
        if (value === state.wanted) return ['ok'];
        const isDone = value === state.last;
        state.last = value;
        return [isDone ? 'different' : 'changing'];
    };

    const choose = (number, wanted) => {
        const element = find(number);
        if (!element) return ['gone'];
        if (element.localName !== 'select') return ['no menu', kindOf(element)];
        if (isDisabled(element)) return ['disabled'];
        if (wanted.length !== 1 && !element.multiple) return ['one only'];
        const options = [...element.options], names = optionsOf(element);
        const chosen = [];
        for (const text of wanted.map(text => plain(text).toLowerCase())) {
            const similar = options.filter((_, index) => names[index].toLowerCase().includes(text));
            const found = options.find((_, index) => names[index].toLowerCase() === text)
                ?? options.find(({ value }) => value.toLowerCase() === text)
                ?? (similar.length === 1 ? similar[0] : null);
            if (!found) return ['no option', names.slice(0, 200).map(name => short(name, 80)).join(' / ')];
            if (isDisabled(found)) return ['disabled'];
            chosen.push(found);
        }
        for (const option of options) option.selected = chosen.includes(option);
        const { Event } = element.ownerDocument.defaultView;
        element.dispatchEvent(new Event('input', { bubbles: true }));
        element.dispatchEvent(new Event('change', { bubbles: true }));
        return ['ok'];
    };

    const rootOf = page => page.scrollingElement ?? page.documentElement;
    // Whether there is more in an element than shows, and people can scroll there.
    const isScroller = element => element.scrollHeight > element.clientHeight + 1
        && ['auto', 'scroll'].includes(styleOf(element).all.overflowY);
    // The page, or the biggest part that scrolls if the page itself doesn't.
    const mainPart = () => {
        let part = rootOf(document), most = 0;
        if (part.scrollHeight > innerHeight + 1) return part;
        for (const element of document.querySelectorAll('body *')) {
            const size = element.clientHeight * element.clientWidth;
            if (size > most && isScroller(element)) [part, most] = [element, size];
        }
        return part;
    };

    const scroll = direction => {
        const page = rootOf(document), part = mainPart();
        const height = part === page ? innerHeight : part.clientHeight;
        const top = {
            up: part.scrollTop - height * 0.8,
            down: part.scrollTop + height * 0.8,
            top: 0,
            bottom: part.scrollHeight,
        }[direction];
        part.scrollTo({ top, behavior: 'instant' });
        return ['ok', part.scrollTop, Math.max(part.scrollHeight - height, 0)];
    };

    // The window onto what scrolls, with its four edges, and which part of what is in there someone
    // wants: an element, or everything.
    const viewOf = number => {
        const element = number === null ? null : find(number);
        if (number !== null && !element) return null;
        let part = element ? null : mainPart();
        for (let node = element?.parentNode; node && !part; node = node.parentNode ?? node.host)
            if (node.nodeType === Node.ELEMENT_NODE && isScroller(node)) part = node;
        const root = rootOf((element ?? part).ownerDocument), { defaultView } = root.ownerDocument;
        // What the page itself has too much of scrolls the window, whatever its style says.
        if (!part || part === root.ownerDocument.body || part === root.ownerDocument.documentElement)
            part = root;
        const [moveX, moveY] = offset(root);
        let left = 0, top = 0, width = defaultView.innerWidth, height = defaultView.innerHeight;
        if (part !== root) {
            const box = part.getBoundingClientRect();
            [left, top] = [box.left + part.clientLeft, box.top + part.clientTop];
            [width, height] = [part.clientWidth, part.clientHeight];
        }
        const view = {
            part, isPage: part === root && !defaultView.frameElement,
            left: Math.max(left + moveX, 0), right: Math.min(left + moveX + width, innerWidth),
            top: Math.max(top + moveY, 0), bottom: Math.min(top + moveY + height, innerHeight),
            from: 0, to: part.scrollHeight,
        };
        // How much of the part is above the window.
        view.start = view.top - (top + moveY);
        if (element) {
            const box = element.getBoundingClientRect();
            view.left = Math.max(view.left, box.left + moveX);
            view.right = Math.min(view.right, box.right + moveX);
            view.from = Math.max(box.top - top + part.scrollTop, 0);
            view.to = Math.min(box.bottom - top + part.scrollTop, part.scrollHeight);
        }
        return view;
    };
    const describeView = ({ part, start, isPage, left, top, right, bottom, from, to }) =>
        ['ok', left, top, right, bottom, from, to, part.scrollTop + start, isPage ? '' : 'part'];

    // Says where an element or everything is, for a picture of it.
    const area = number => {
        if (number !== null) {
            const element = find(number);
            if (!element) return ['gone'];
            const { width, height } = element.getBoundingClientRect();
            if (width < 1 || height < 1 || opacityOf(element) < FAINT) return ['hidden'];
            for (let outer = element; outer; outer = outer.ownerDocument.defaultView.frameElement) {
                const { top, bottom } = outer.getBoundingClientRect();
                const { defaultView } = outer.ownerDocument;
                if (top < 0 || bottom > defaultView.innerHeight || isScrolledAway(outer))
                    outer.scrollIntoView({ block: 'center', inline: 'nearest', behavior: 'instant' });
            }
        }
        const view = viewOf(number);
        if (view.right - view.left < 1 || view.bottom - view.top < 1) return ['out of sight'];
        return describeView(view);
    };
    // Whether something around an element shows other parts of what is in there.
    const isScrolledAway = element => {
        const { top, bottom } = element.getBoundingClientRect();
        for (let node = element.parentElement; node; node = node.parentElement) {
            if (!isScroller(node) || node === rootOf(node.ownerDocument)) continue;
            const box = node.getBoundingClientRect();
            if (top < box.top || bottom > box.bottom) return true;
        }
        return false;
    };

    // Scrolls so that this line of what `area` found is the first one that shows.
    const moveTo = (number, line) => {
        const view = viewOf(number);
        if (!view) return ['gone'];
        view.part.scrollTo({ top: line - view.start, behavior: 'instant' });
        return describeView(viewOf(number));
    };

    // Where everything is that has a number and can be clicked: its number and its four edges.
    const labels = () => {
        const all = [];
        // Whether something covers an element takes long to find out in a large page. Then the rest
        // counts as not covered.
        let end = null;
        for (const number of elements.keys()) {
            const element = find(number);
            if (!element) continue;
            const isThere = ({ width, height }) => width > 0 && height > 0;
            let seen = element, box = element.getBoundingClientRect();
            if (!isThere(box)) {
                seen = labelsOf(element).find(label => isThere(label.getBoundingClientRect()));
                if (!seen) continue;
                box = seen.getBoundingClientRect();
            }
            const { left, top, right, bottom } = box, [moveX, moveY] = offset(seen);
            // Most of a long page is out of sight, and the rest of this takes a while.
            if (bottom + moveY < 0 || top + moveY > innerHeight) continue;
            if (!isField(element) && opacityOf(element) < FAINT) continue;
            end ??= performance.now() + MOST_TIME;
            if (performance.now() < end && placeOf(seen)[0] !== 'ok') continue;
            all.push(number, left + moveX, top + moveY, right + moveX, bottom + moveY);
            if (all.length >= 5 * MOST_LABELS) break;
        }
        return ['ok', ...all];
    };

    // What is at this place, also in frames, and where that is for it.
    const at = (x, y) => {
        let hit = topmost(document, x, y);
        while (hit?.localName === 'iframe' && hit.contentDocument) {
            const { left, top } = hit.getBoundingClientRect();
            [x, y] = [x - left - hit.clientLeft, y - top - hit.clientTop];
            hit = topmost(hit.contentDocument, x, y);
        }
        return [hit, x, y];
    };

    // Picks up what a page wants to have dragged and dropped. The engine knows only a mouse that
    // moves, so such a page gets its events from here. Says `no` if a mouse that moves is enough.
    const pickUp = (x, y) => {
        const from = at(x, y), source = from[0]?.closest('[draggable=true]');
        if (!source) return ['no'];
        const data = new Map();
        const nameOf = kind => `${kind}`.toLowerCase().replace(/^text$/, 'text/plain');
        const dataTransfer = {
            dropEffect: 'move', effectAllowed: 'all', files: [], items: [],
            get types() { return [...data.keys()]; },
            setData: (kind, text) => void data.set(nameOf(kind), `${text}`),
            getData: kind => data.get(nameOf(kind)) ?? '',
            clearData: kind => kind === undefined ? data.clear() : void data.delete(nameOf(kind)),
            setDragImage: () => {},
        };
        // Returns whether the page leaves the rest to the browser.
        const tell = (name, [target, clientX, clientY]) => {
            const { defaultView: view } = target.ownerDocument;
            const event = new view.MouseEvent(name, { bubbles: true, cancelable: true,
                composed: true, view, clientX, clientY });
            Object.defineProperty(event, 'dataTransfer', { value: dataTransfer });
            return target.dispatchEvent(event);
        };
        if (!tell('dragstart', from)) return ['no'];
        window[KEY].drop = (x, y) => {
            const to = at(x, y);
            if (to[0]) {
                tell('dragenter', to);
                // A page that takes something says so by stopping the browser.
                tell(tell('dragover', to) ? 'dragleave' : 'drop', to);
            }
            if (source.isConnected) tell('dragend', [source, to[1], to[2]]);
        };
        return ['ok'];
    };
    const drop = (x, y) => {
        window[KEY].drop?.(x, y);
        window[KEY].drop = null;
        return ['ok'];
    };

    return { area, choose, drop, file, labels, locate, moveTo, pickUp, prepare, press, read, scroll,
        scrollTo, valueOf };
})()
