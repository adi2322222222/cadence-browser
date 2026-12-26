// Stands in for scripts that recognise a computer. Everyone looks the same to it.
(() => {
    const visitor = { visitorId: '0'.repeat(32), confidence: { score: 0 }, components: {}, version: '3' };
    const parts = [];
    const Fingerprint2 = function () {};
    Fingerprint2.prototype.get = (options, done = options) => setTimeout(done, 1, visitor.visitorId, parts);
    Object.assign(Fingerprint2, {
        get: (options, done = options) => setTimeout(done, 1, parts), getPromise: async () => parts,
        x64hash128: () => visitor.visitorId,
    });
    const agent = { get: async () => visitor };
    window.Fingerprint2 = Fingerprint2;
    window.FingerprintJS = { load: async () => agent, hashComponents: () => visitor.visitorId };
})();
