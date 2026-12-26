// Gives websites less to recognise this computer by. Every page runs this first. What it changes still
// looks like a part of the browser, because `toString` of a proxy says so.
(options => {
    'use strict';
    const { isStrict, seed } = options;
    const wrap = (owner, name, apply) => {
        const old = owner && Object.getOwnPropertyDescriptor(owner, name);
        if (!old) return;
        const part = old.get ? 'get' : 'value';
        if (typeof old[part] !== 'function') return;
        Object.defineProperty(owner, name, { ...old, [part]: new Proxy(old[part], { apply }) });
    };

    // Asks websites not to sell or share what they learn. The network says the same.
    Object.defineProperty(Navigator.prototype, 'globalPrivacyControl', {
        get: new Proxy(function () {}, { apply: () => true }), configurable: true, enumerable: true,
    });

    // Most computers have one of these two.
    wrap(Navigator.prototype, 'hardwareConcurrency', (get, self) =>
        Reflect.apply(get, self, []) < 8 || isStrict ? 4 : 8);

    // Who made the graphics card, and which one it is.
    const [VENDOR, RENDERER, REAL_VENDOR, REAL_RENDERER] = [0x1F00, 0x1F01, 0x9245, 0x9246];
    const contexts = ['WebGLRenderingContext', 'WebGL2RenderingContext']
        .map(name => globalThis[name]?.prototype).filter(Boolean);
    for (const context of contexts) {
        wrap(context, 'getParameter', (get, self, [name, ...rest]) => {
            const answer = Reflect.apply(get, self, [name, ...rest]);
            return [VENDOR, RENDERER, REAL_VENDOR, REAL_RENDERER].includes(name) && answer !== null
                ? 'Servo' : answer;
        });
    }

    if (!isStrict) return;

    // The same drawing comes out a little different on every computer. So this changes a few dots by
    // one step, which nobody can see: always the same ones for a website, and others for the next.
    const blur = data => {
        let hash = seed;
        for (let i = 0; i < data.length; i += 4) {
            const color = data[i] | data[i + 1] << 8 | data[i + 2] << 16 | data[i + 3] << 24;
            hash = Math.imul(hash ^ color, 0x01000193) >>> 0;
            // An empty dot stays empty.
            if (data[i + 3] === 0 || (hash >>> 11 & 31) !== 0) continue;
            const place = i + (hash >>> 16) % 3;
            data[place] += data[place] < 128 ? 1 : -1;
        }
        return data;
    };
    const { getImageData, putImageData, drawImage } = CanvasRenderingContext2D.prototype;
    const { getContext } = HTMLCanvasElement.prototype;
    const copy = canvas => {
        const other = document.createElement('canvas');
        [other.width, other.height] = [canvas.width, canvas.height];
        if (!other.width || !other.height) return canvas;
        const context = Reflect.apply(getContext, other, ['2d']);
        try {
            Reflect.apply(drawImage, context, [canvas, 0, 0]);
            const picture = Reflect.apply(getImageData, context, [0, 0, other.width, other.height]);
            blur(picture.data);
            Reflect.apply(putImageData, context, [picture, 0, 0]);
        } catch {
            // Nobody may read this one. The real function says so.
            return canvas;
        }
        return other;
    };
    for (const name of ['toDataURL', 'toBlob']) {
        wrap(HTMLCanvasElement.prototype, name, (read, self, args) =>
            Reflect.apply(read, self instanceof HTMLCanvasElement ? copy(self) : self, args));
    }
    wrap(CanvasRenderingContext2D.prototype, 'getImageData', (read, self, args) => {
        const picture = Reflect.apply(read, self, args);
        blur(picture.data);
        return picture;
    });
    for (const context of contexts) {
        wrap(context, 'readPixels', (read, self, args) => {
            Reflect.apply(read, self, args);
            if (args[6] instanceof Uint8Array) blur(args[6]);
        });
    }
})
