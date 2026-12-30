const { createElement: h, useState, useEffect } = require("react");
const { Detail, OAuth } = require("@raycast/api");
exports.default = function Command() {
  const [said, say] = useState("starting");
  useEffect(() => { (async () => {
    const client = new OAuth.PKCEClient({ redirectMethod: OAuth.RedirectMethod.Web, providerName: "Example", description: "Connect your account" });
    const request = await client.authorizationRequest({ endpoint: "https://example.com/authorize", clientId: "id", scope: "read" });
    say("asked");
    const { authorizationCode } = await client.authorize(request);
    await client.setTokens({ accessToken: authorizationCode });
    say(`code ${(await client.getTokens()).accessToken}`);
  })().catch((e) => say(e.message)); }, []);
  return h(Detail, { markdown: said });
};
