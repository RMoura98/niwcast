const { createElement: h, useState, useEffect } = require("react");
const { List, ActionPanel, Action, LocalStorage, getPreferenceValues, confirmAlert, showToast } = require("@raycast/api");
exports.default = function Command() {
  const [count, setCount] = useState(0);
  const [saved, setSaved] = useState("nothing");
  useEffect(() => { LocalStorage.getItem("saved").then((v) => setSaved(v ?? "nothing")); }, []);
  const add = async () => {
    if (!(await confirmAlert({ title: "Add one?" }))) return;
    setCount((c) => c + 1);
    await LocalStorage.setItem("saved", "yes");
    await showToast({ title: "Added" });
  };
  return h(List, null, h(List.Item, {
    title: `count ${count}`, subtitle: `saved ${saved}, token ${getPreferenceValues().token.length}`, icon: "icon.svg",
    actions: h(ActionPanel, null, h(Action, { title: "Add", onAction: add })),
  }));
};
