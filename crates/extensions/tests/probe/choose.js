const { createElement: h, useState } = require("react");
const { Form, environment } = require("@raycast/api");
exports.default = function Command(props) {
  const [files, setFiles] = useState([]);
  return h(Form, null, h(Form.TextField, { id: "name", title: "Name" }),
    h(Form.FilePicker, { id: "files", title: "Files", value: files, onChange: setFiles, canChooseDirectories: true }),
    h(Form.Description, { text: `chosen ${files.join("|")}, look ${environment.appearance}, asked ${props.arguments.first}-${props.arguments.second}` }));
};
