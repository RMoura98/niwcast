# Niwcast privacy policy

Niwcast has no account, ads or telemetry. We don't collect or receive your data.

## Stored on your PC

- Settings, quicklinks, custom commands, notes, snippets and AI chats with their attached files.
- Which apps and emoji you use, so search can rank them, the calculations you used, and an index of file
  names for file search.
- Clipboard history. It is on from the start and keeps entries for 90 days, unless you change that. Pinned entries stay.
  Copies from common password managers are skipped, but a password copied from another app can be recorded.
- API keys, the flight key, calendar links and the Google Calendar sign-in.
- A small log of events and errors. It doesn't record what you type or copy.

Clipboard history, keys, calendar links and the Google sign-in are encrypted for your Windows account. The rest isn't encrypted by Niwcast. If
you open a copied picture's folder or drag the picture out, a normal copy of it stays on your PC until Niwcast next starts.

If you turn on sync or make a backup, a copy of what you choose goes to the folder you choose, without encryption. API keys
are never included.

Dictation turns speech into text on your PC. Your voice is never saved or uploaded. The camera preview isn't saved or
uploaded either, and a photo you take goes only to your clipboard.

If you turn on snippets, Niwcast watches your typing for your snippet keywords. It keeps only the last few characters, in
memory, and never saves or sends them.

## When Niwcast goes online

- **Currency conversions:** typing one downloads the day's rates from the European Central Bank. What you typed isn't sent.
- **Weather card:** sends the position of the city you chose to MET Norway.
- **Flight card:** sends the flight number, the date and your own key to AeroDataBox, through api.market.
- **Calendar:** reads the calendar links you add.
- **Google Calendar:** only if you sign in. Niwcast reads the events of your main calendar and adds the ones you create. This
  goes between your PC and Google, and nobody else gets it, us included. Events are kept in memory only. Signing out deletes
  the sign-in from your PC and asks Google to end it. You can also remove Niwcast in your
  [Google Account](https://myaccount.google.com/connections). Niwcast's use of what it gets from Google follows the
  [Google API Services User Data Policy](https://developers.google.com/terms/api-services-user-data-policy), including the
  Limited Use requirements.
- **AI:** off until you turn it on. It sends your messages, attached files and the text you selected to the AI provider or
  apps you set up. If you connect tools (MCP servers), it also talks to those. With usage alerts on, it regularly asks for
  your plan's limits.
- **Dictation:** downloads the speech model you pick from GitHub.

Quicklinks and other links open in your browser. These services see your IP address and have their own privacy policies.

Niwcast's windows are shown by Microsoft Edge WebView2, a part of Windows covered by
[Microsoft's privacy statement](https://www.microsoft.com/privacy/privacystatement). The setup file downloads it from
Microsoft if it is missing.

## Your control

Niwcast goes online only for the features you use. You can turn clipboard history off, and delete your clipboard history,
calculations, notes, snippets and chats in Niwcast.

Questions? [Open an issue on GitHub](https://github.com/RMoura98/niwcast/issues). Issues are public, so leave out anything
private.
