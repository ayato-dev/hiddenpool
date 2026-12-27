// A worker without a page of its own tells whoever comes what it sees of the browser.
const answer = async port => port.postMessage({
  agent: navigator.userAgent,
  platform: navigator.platform,
  vendor: navigator.vendor ?? null,
  card: (gl => gl && gl.getExtension('WEBGL_debug_renderer_info') && [37445, 37446]
    .map(name => gl.getParameter(name)))(new OffscreenCanvas(1, 1).getContext('webgl')),
  chrome: ['userAgentData', 'deviceMemory', 'connection'].filter(name => name in navigator)
    .concat(['chrome', 'NavigatorUAData'].filter(name => name in globalThis)),
  headers: await (await fetch('/headers')).text(),
});
self.onconnect = event => answer(event.ports[0]);
self.onmessage = event => answer(event.ports[0]);
