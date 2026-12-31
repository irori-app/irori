# Share a small extension

This directory is for examples people can read and reuse. To suggest one, open a pull request. Including your source here does not publish it in the signed online catalog.

1. Put just `extension.json` and `index.js` in a folder named after your ID, such as `community.lantern`. Keep secrets, user data, dependencies and generated files out. Use a new version when you change either file.
2. Run `irori ext check examples/extensions/community/community.lantern --hub` from the repository root. Test your own code in a fresh profile and check the ZIP as [described here](../README.md).
3. Run `python3 scripts/extension_catalog.py --write`. Review [the index](../catalog.json) and include it in the same pull request. Explain the feature, requested permissions, license, test steps and how to disable it.

Reviewers can run `python3 scripts/extension_catalog.py --base origin/main` once the base includes the index. Check the source, version increase, network destinations and changes in permissions before running any code. The index contains hashes of source files. It does not establish trust or authorize installation.

For distribution, follow the [release and withdrawal guide](../../../docs/EXTENSIONS.md#24-preparing-a-release-or-withdrawal). Maintainers review the packet and publish approved releases separately. Remove a withdrawn example from this directory and rebuild the index. An online release also needs a signed withdrawal.
