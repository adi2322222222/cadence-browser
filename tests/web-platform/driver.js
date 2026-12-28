// Takes the place of `resources/testdriver-vendor.js`, with which a web platform test asks for
// something that only a browser or a person can do.
// `crates/engine/examples/web_platform_tests.rs` hears what this writes, and does it.
{
  const ask = (what) => console.log("the browser has to: " + what);

  Object.assign(window.test_driver_internal, {
    // Nobody is there to do anything else by hand.
    in_automation: true,

    click(element, { x, y }) {
      // The place is one in the page of the element, which can be a frame.
      for (let view = element.ownerDocument.defaultView; view.frameElement; view = view.parent) {
        const frame = view.frameElement.getBoundingClientRect();
        x += frame.x + view.frameElement.clientLeft;
        y += frame.y + view.frameElement.clientTop;
      }
      return new Promise((resolve) => {
        element.addEventListener("click", () => setTimeout(resolve), { capture: true, once: true });
        ask(`click ${x} ${y}`);
      });
    },

    async delete_all_cookies() {
      const mark = "deleted-by-the-browser=not-yet";
      document.cookie = mark;
      // The browser hears this on another way than the cookie, so it can be too early.
      while (document.cookie.includes(mark)) {
        ask("delete all cookies");
        await new Promise((resolve) => setTimeout(resolve, 20));
      }
    },
  });
}
