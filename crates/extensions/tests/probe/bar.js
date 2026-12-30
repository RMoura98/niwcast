const { createElement: h, useState } = require("react");
const { MenuBarExtra, open, showHUD } = require("@raycast/api");
exports.default = function Command() {
  const [count, setCount] = useState(3);
  return h(MenuBarExtra, { title: String(count), tooltip: "Unread" },
    h(MenuBarExtra.Item, { title: "Add one", onAction: () => setCount((c) => c + 1) }),
    h(MenuBarExtra.Section, { title: "Links" }, h(MenuBarExtra.Item, { title: "Open page", onAction: () => open("https://example.com/") }), h(MenuBarExtra.Item, { title: "Only text" })),
    h(MenuBarExtra.Submenu, { title: "More" }, h(MenuBarExtra.Item, { title: "Say hello", onAction: () => showHUD("Hello") })));
};
