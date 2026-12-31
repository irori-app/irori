# Share a small extension

This directory is for examples people can read and reuse. To suggest one, open a pull request. Including your source here does not publish it in the signed online catalog.

1. Put just `extension.json` and `index.js` in a folder named after your ID, such as `community.lantern`. Keep secrets, user data, dependencies and generated files out. Use a new version when you change either file.
2. Run `irori ext check examples/extensions/community/community.lantern --hub` from the repository root. Test your own code in a fresh profile and check the ZIP as [described here](../README.md).
3. Run `python3 scripts/extension_catalog.py --write`. Review [the index](../catalog.json) and include it in the same pull request. Explain the feature, requested permissions, license, test steps and how to disable it.

Reviewers can run `python3 scripts/extension_catalog.py --base origin/main` once the base includes the index. Check the source, version increase, network destinations and changes in permissions before running any code. The index contains hashes of source files. It does not establish trust or authorize installation.

For distribution, follow the [release and withdrawal guide](../../../docs/EXTENSIONS.md#24-preparing-a-release-or-withdrawal). Maintainers review the packet and publish approved releases separately. Remove a withdrawn example from this directory and rebuild the index. An online release also needs a signed withdrawal.

## Review and maintenance

Before sharing, check the ZIP and screenshot for names, paths, account details and keys. The desktop Studio prepares a packet on your computer. Nothing is sent by that step. A source pull request remains an option even if you cannot use the online service.

For a catalog candidate, record the following in the review.

1. Confirm the author's identity, license, public contact, version increase and compatibility. Compare the files and checksum with the packet. Read the code before testing it. Explain any new access in plain language.
2. Test the exact archive in an isolated profile. Try an empty library, a refused permission and a missing service. Check that disabling the extension restores the native controls. Send back a specific failed step and the expected result if anything needs work.
3. In staging, install through the signed catalog, update, decline new access and withdraw the affected version. Check that a revoked version stays blocked and a permitted replacement works. Repeat on Linux, Windows and macOS. Keep the production trust root separate from staging.
4. A maintainer decides whether to publish. Record the decision and follow-up in the review. Suggest a highlight only if the extension solves a distinct task, has a reproducible example, requests minimal access and has an active maintainer. Disclose any personal connection to it.

To [report a problem](https://github.com/irori-app/irori/issues/new/choose), include the ID, version, platform and shortest steps to reproduce it. Remove personal details. For sensitive reports, follow the [security policy](../../../SECURITY.md). Disable a broken extension while waiting. If you maintain it, link the fix or withdrawal to the report.
