# Code signing policy

Free code signing provided by [SignPath.io](https://about.signpath.io), certificate by
[SignPath Foundation](https://signpath.org).

**Not in place yet:** we are applying to SignPath Foundation. Until it accepts Niwcast, the setup file has no Windows signature
and Windows says the publisher is unknown.

## What gets signed

`niwcast.exe`, `niwcast-dictation-helper.exe` and the setup file. They are built from this repository's source by the
[release workflow](.github/workflows/release.yml) on GitHub's machines, and a person approves each release. Nothing built on a
personal computer is signed.

The setup file also holds unsigned files from other open-source projects: the speech libraries sherpa-onnx and ONNX Runtime, and
the uninstaller and helper files made by NSIS and Tauri.

## Team

- Committer and reviewer: [RMoura98](https://github.com/RMoura98), who reviews every change from others before it is merged
- Approver: [RMoura98](https://github.com/RMoura98)

## Privacy

Niwcast checks GitHub for new versions, which you can turn off. Apart from that, this program will not transfer any information
to other networked systems unless specifically requested by the user or the person installing or operating it. The
[privacy policy](PRIVACY.md) lists every feature that goes online.

## Updates have a signature of their own

Niwcast installs an update only if it is signed with Niwcast's update key. This works with or without the Windows signature.

## Report a problem

If you think a signed file is harmful or wasn't built from this repository, [open an issue](https://github.com/RMoura98/niwcast/issues)
or write to support@signpath.io.

## For maintainers

The release workflow signs only when a tag is pushed and the secret `SIGNPATH_API_TOKEN` exists. Each release then waits for
**two approvals** in SignPath, up to an hour each: first the two programs, then the setup file made around them.

| Kind | Name | Value |
|---|---|---|
| Secret | `SIGNPATH_API_TOKEN` | Token of a SignPath user who may submit to the signing policy |
| Variable | `SIGNPATH_ORGANIZATION_ID` | SignPath organization ID |
| Secret | `UPDATE_KEY` | Private half of the update key, needed for every release |

In SignPath, the project is `niwcast`, the signing policy `release-signing`, and the artifact configurations `programs` and
`setup` are copies of the files in [.signpath/artifact-configurations](.signpath/artifact-configurations).
