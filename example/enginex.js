// The smallest page contract: `ready` settles when the page can be drawn, and `seek(t)` draws the moment `t` (in seconds).
// The same `t` always has to give the same picture, so a page never uses the clock or Math.random.
export function scene(draw, ready = document.fonts.ready) {
  window.enginex = { ready, seek: draw };
  // Opened in a normal browser, the page simply plays.
  if (!navigator.webdriver) {
    const start = performance.now();
    const play = () => { draw((performance.now() - start) / 1000 % 3); requestAnimationFrame(play); };
    ready.then(play);
  }
}
