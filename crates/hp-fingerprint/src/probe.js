// What a site can find out by itself: in a page, in a frame inside it and in a worker. An
// expression that gives a promise.
(async () => {
  const facts = scope => {
    const { navigator } = scope;
    // Firefox shows a script from beside the page only a shadow of the page's own things.
    const { Intl, Date } = scope.wrappedJSObject ?? scope;
    return {
      agent: navigator.userAgent,
      platform: navigator.platform,
      cores: navigator.hardwareConcurrency,
      memory: navigator.deviceMemory ?? null,
      languages: [...navigator.languages],
      zone: new Intl.DateTimeFormat().resolvedOptions().timeZone,
      // The language the browser itself writes in.
      locale: new Intl.DateTimeFormat().resolvedOptions().locale,
      offset: new Date(2026, 0, 1).getTimezoneOffset(),
    };
  };
  const within = (milliseconds, work) => Promise.race([
    work.catch(error => ({ error: String(error) })),
    new Promise(done => setTimeout(() => done({ error: 'silent' }), milliseconds)),
  ]);
  const frame = document.createElement('iframe');
  (document.body ?? document.documentElement).append(frame);
  const worker = within(5000, new Promise((done, fail) => {
    const code = `postMessage((${facts})(self))`;
    const worker = new Worker(URL.createObjectURL(new Blob([code])));
    worker.onmessage = event => done(event.data);
    worker.onerror = event => fail(event.message);
  }));
  const calls = within(6000, new Promise(done => {
    if (typeof RTCPeerConnection === 'undefined') return done(null);
    const found = [];
    const peer = new RTCPeerConnection({ iceServers: [{ urls: 'stun:STUN' }] });
    peer.createDataChannel('x');
    setTimeout(() => done(found), 4000);
    peer.onicecandidate = event => {
      if (!event.candidate) return done(found);
      if (event.candidate.candidate) found.push(event.candidate.candidate);
    };
    peer.createOffer().then(offer => peer.setLocalDescription(offer));
  }));
  const location = within(2000, (async () =>
    (await navigator.permissions.query({ name: 'geolocation' })).state)());
  // The version of the system, for the browsers that tell it.
  const version = within(2000, (async () => {
    const told = await navigator.userAgentData?.getHighEntropyValues(['platformVersion']);
    return told?.platformVersion ?? null;
  })());
  const battery = within(2000, (async () => (await navigator.getBattery?.())?.level ?? null)());
  const gpu = within(3000, (async () => {
    const context = document.createElement('canvas').getContext('webgl');
    const words = context.getExtension('WEBGL_debug_renderer_info');
    return context.getParameter(words ? words.UNMASKED_RENDERER_WEBGL : context.RENDERER);
  })());
  return {
    gpu: await gpu,
    touch: {
      points: navigator.maxTouchPoints,
      events: 'ontouchstart' in window,
      // No Chrome on a phone knows them.
      desk: 'EyeDropper' in window || 'hid' in navigator,
      // The page itself is wider on a phone unless it says that it is made for one.
      width: outerWidth,
      upright: matchMedia('(orientation: portrait)').matches,
    },
    page: facts(window),
    frame: facts(frame.contentWindow),
    worker: await worker,
    screen: [screen.width, screen.height],
    // What the bars of the system leave of it.
    free: screen.availHeight,
    density: devicePixelRatio,
    version: await version,
    battery: await battery,
    driven: navigator.webdriver ?? false,
    calls: await calls,
    location: await location,
  };
})()
