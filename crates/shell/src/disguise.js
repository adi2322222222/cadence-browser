// Gives websites less to recognise this computer by. Every page runs this first. What it changes still
// looks like a part of the browser, because `toString` of a proxy says so.
(isStrict => {
    'use strict';
    // A page can put its own functions in the place of these later. Then it would see what is behind
    // the disguise, so this takes them now. For the same reason, a proxy gets no `prototype`.
    const { apply, defineProperty, getOwnPropertyDescriptor } = Reflect;
    const disguise = (real, instead) => new Proxy(real, { __proto__: null, apply: instead });
    const wrap = (owner, name, instead) => {
        const old = owner && getOwnPropertyDescriptor(owner, name);
        if (!old) return;
        const part = old.get ? 'get' : 'value';
        const real = old[part];
        if (typeof real !== 'function') return;
        const answer = (_, self, args) => instead(apply(real, self, args), args);
        defineProperty(owner, name, { ...old, [part]: disguise(real, answer) });
    };

    // Asks websites not to sell or share what they learn. The network says the same.
    defineProperty(Navigator.prototype, 'globalPrivacyControl', {
        get: disguise(function () {}, () => true), configurable: true, enumerable: true,
    });

    // Most computers have one of these two.
    wrap(Navigator.prototype, 'hardwareConcurrency', cores => cores < 8 || isStrict ? 4 : 8);

    // Who made the graphics card, and which one it is.
    const [VENDOR, RENDERER, REAL_VENDOR, REAL_RENDERER] = [0x1F00, 0x1F01, 0x9245, 0x9246];
    for (const name of ['WebGLRenderingContext', 'WebGL2RenderingContext']) {
        wrap(globalThis[name]?.prototype, 'getParameter', (answer, args) => {
            const what = args[0];
            const tells = what === VENDOR || what === RENDERER
                || what === REAL_VENDOR || what === REAL_RENDERER;
            return tells && answer !== null ? 'Servo' : answer;
        });
    }
})
