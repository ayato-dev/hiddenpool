// The button and the keys of an extension that may have none itself. They only pass on.
(({ main, isForPages }) => {
    const pixels = async address => {
        const picture = await createImageBitmap(await (await fetch(address)).blob());
        const canvas = new OffscreenCanvas(picture.width, picture.height).getContext('2d');
        canvas.drawImage(picture, 0, 0);
        return canvas.getImageData(0, 0, picture.width, picture.height);
    };
    const calls = {
        getAll: () => chrome.commands.getAll(),
        setIcon: async ({ pictures, ...rest }) => {
            const sizes = Object.entries(pictures);
            const all = await Promise.all(sizes.map(async ([size, one]) => [size, await pixels(one)]));
            const imageData = all[0][0] === '' ? all[0][1] : Object.fromEntries(all);
            return chrome.action.setIcon({ ...rest, imageData });
        },
        setPopup: ({ popup, ...rest }) => {
            const own = popup && `popup.html?${new URLSearchParams({ page: popup })}`;
            return chrome.action.setPopup({ ...rest, popup: own });
        },
    };
    chrome.runtime.onMessageExternal.addListener(({ name, told }, sender, answer) => {
        if (sender.id !== main) {
            return false;
        }
        const call = calls[name] ?? (async (...given) => chrome.action[name](...given));
        // A tab may be gone by now.
        const failed = error => { console.warn(name, error); answer({}); };
        call(...told).then(value => { answer({ value }); }, failed);
        return true;
    });
    const tell = message => { chrome.runtime.sendMessage(main, message).catch(() => {}); };
    chrome.action.onClicked.addListener(({ id }) => { tell({ clicked: true, tab: id }); });
    chrome.commands?.onCommand.addListener(command => { tell({ command }); });
    if (isForPages) {
        chrome.action.disable();
    }
})
