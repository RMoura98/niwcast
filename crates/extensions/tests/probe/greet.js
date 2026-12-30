const { showToast, updateCommandMetadata, environment } = require("@raycast/api");
exports.default = async (props) => {
  await updateCommandMetadata({ subtitle: `${environment.launchType} ${props.arguments.who}` });
  await showToast({ title: `Hello ${props.arguments.who}` });
};
