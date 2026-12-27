// What opens under the button: a page of the extension it belongs to.
(({ main, prefix, popup }) => {
    const home = `chrome-extension://${main}`;
    const page = new URL(new URLSearchParams(location.search).get('page') ?? popup, home);
    // Under this name the extension has a copy that may be shown here.
    page.pathname = page.pathname.replace(/[^/]*$/, name => prefix + name);
    const inside = document.createElement('iframe');
    inside.src = page.href;
    addEventListener('message', ({ origin, data }) => {
        if (origin !== home) {
            return;
        }
        if (data.isOver) {
            close();
            return;
        }
        inside.style.width = `${data.width}px`;
        inside.style.height = `${data.height}px`;
    });
    document.body.append(inside);
})
