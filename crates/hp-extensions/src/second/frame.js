// In a page of the extension that its button shows inside itself: it says how large it is.
(({ button }) => {
    const outside = `chrome-extension://${button}`;
    if (location.ancestorOrigins[0] !== outside) {
        return;
    }
    const tell = message => { parent.postMessage(message, outside); };
    window.close = () => { tell({ isOver: true }); };
    addEventListener('DOMContentLoaded', () => {
        const root = document.documentElement;
        const measure = () => {
            // As the browser does it with the page of a button.
            const own = root.style.width;
            root.style.width = 'min-content';
            const { width, height } = root.getBoundingClientRect();
            root.style.width = own;
            tell({ width: Math.ceil(width), height: Math.ceil(height) });
        };
        const watcher = new ResizeObserver(measure);
        watcher.observe(root);
        watcher.observe(document.body);
    });
})
