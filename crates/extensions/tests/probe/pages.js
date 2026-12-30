const { createElement: h, useState } = require("react");
const { List, ActionPanel, Action, Icon, showToast, Toast } = require("@raycast/api");
// Pages, menus and texts: what a list can ask of the launcher.
exports.default = function Command() {
  const [count, setCount] = useState(20);
  const [kind, setKind] = useState("");
  const [text, setText] = useState("");
  const [late, setLate] = useState([]);
  const say = (title, more) => showToast({ title, style: Toast.Style.Failure, ...more });
  return h(List, {
    searchBarPlaceholder: "Find a number", navigationTitle: "Numbers", filtering: false, searchText: text, onSearchTextChange: setText,
    pagination: { pageSize: 20, hasMore: count < 60, onLoadMore: (page) => setTimeout(() => setCount((c) => c + 20), 30) },
    searchBarAccessory: h(List.Dropdown, { tooltip: "Kind", onChange: setKind, defaultValue: "odd" }, h(List.Dropdown.Item, { title: "Even", value: "even" }), h(List.Dropdown.Item, { title: "Odd", value: "odd" })),
  }, Array.from({ length: count }, (_, i) => h(List.Item, {
    key: i, title: `${kind} ${i}`, subtitle: `text ${text}`, icon: { fileIcon: "C:\\Windows\\notepad.exe" }, quickLook: { path: __filename },
    actions: h(ActionPanel, null,
      h(Action, { title: "Two messages", icon: Icon.Star, onAction: async () => { await say("First"); await say("Second", { primaryAction: { title: "Again", shortcut: { modifiers: ["cmd"], key: "g" }, onAction: (toast) => { toast.title = "Changed"; } } }); } }),
      h(ActionPanel.Section, { title: "Change" },
        h(Action, { title: "Delete", style: Action.Style.Destructive, icon: Icon.Trash, onAction: () => say("Deleted") }),
        h(ActionPanel.Submenu, { title: "Move to", icon: Icon.Folder, onOpen: () => setTimeout(() => setLate(["Home", "Work"]), 50) },
          late.map((title) => h(Action, { key: title, title, onAction: () => say(`Moved to ${title}`) })))),
      h(ActionPanel.Section, { title: "Text" },
        h(Action, { title: "Write hello", onAction: () => setText("hello") }),
        h(Action.ToggleQuickLook, null),
        h(Action.CreateSnippet, { snippet: { name: "Greeting", text: "Hello there" } }),
        h(Action.CreateQuicklink, { quicklink: { name: "Search", link: "https://example.com/?q={Query}" } }))),
  })));
};
