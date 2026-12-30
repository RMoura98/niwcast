const { getSelectedText, getSelectedFinderItems, getDefaultApplication, LocalStorage } = require("@raycast/api");
exports.default = async function () {
  const got = {};
  for (const [name, ask] of Object.entries({ text: getSelectedText, files: getSelectedFinderItems, app: () => getDefaultApplication("a.txt") })) got[name] = await ask().then(() => "ok", (e) => e.message);
  await LocalStorage.setItem("results", JSON.stringify(got));
};
