import type { APIRoute } from 'astro'
import { DISCORD, REPO, SITE, STORES, X_ACCOUNT } from '../data/site'
import { en } from '../i18n/en'
import { entries, slugOf } from '../lib/pages'

export const prerender = true

export const GET: APIRoute = async () => {
  const [features, guides, comparisons, docs] = await Promise.all([
    entries('features', 'en'),
    entries('guides', 'en'),
    entries('compare', 'en'),
    entries('docs', 'en'),
  ])

  const storeList = STORES.map((s) => `${s.name} (${en.home.stores.notes[s.id]})`).join('; ')

  const lines: string[] = [
    '# Irori',
    '',
    `> ${en.site.description}`,
    '',
    'Irori is a free, open-source (GPL-3.0) native Rust and GPUI game launcher for Linux, macOS, and Windows with zero telemetry, zero ads, and no embedded Chromium or Electron browser.',
    '',
    `Supported stores and sources: ${storeList}.`,
    '',
    '## Core Pages',
    '',
    `- [Home](${SITE}/): Overview, supported stores, workflow recordings, performance numbers, and install tabs.`,
    `- [Download](${SITE}/download/): Signed Linux repositories (apt, dnf, zypper, pacman), AppImage, Flatpak, NixOS, macOS Homebrew/DMG, and Windows Scoop/installer/portable builds.`,
    `- [Features](${SITE}/features/): Complete index of Irori features and dark/light screenshots.`,
    `- [Guides](${SITE}/guides/): Step-by-step setup and migration walk-throughs.`,
    `- [Compare](${SITE}/compare/): Honest feature comparisons with Heroic Games Launcher, Playnite, Lutris, LaunchBox, and OpenBoxGL.`,
    `- [Documentation](${SITE}/docs/): Installation, keyboard shortcuts, CLI and irori:// links, environment variables, files, troubleshooting, and FAQ.`,
    `- [Changelog](${SITE}/changelog/): Full release notes pulled from GitHub Releases.`,
    `- [Code Signing Policy](${SITE}/code-signing/): How releases are built, signed, and what network connections Irori makes.`,
    `- [Full LLM Corpus](${SITE}/llms-full.txt): Single-file Markdown dump of all features, guides, comparisons, docs, install commands, and FAQ.`,
    '',
    '## Features',
    '',
    ...features.map((f) => `- [${f.data.title}](${SITE}/features/${slugOf(f.id)}/): ${f.data.summary}`),
    '',
    '## Guides',
    '',
    ...guides.map((g) => `- [${g.data.title}](${SITE}/guides/${slugOf(g.id)}/): ${g.data.summary}`),
    '',
    '## Comparisons',
    '',
    ...comparisons.map((c) => `- [${c.data.title}](${SITE}/compare/${slugOf(c.id)}/): ${c.data.summary}`),
    '',
    '## Documentation',
    '',
    ...docs.map((d) => `- [${d.data.title}](${SITE}/docs/${slugOf(d.id)}/): ${d.data.summary}`),
    '',
    '## Optional',
    '',
    `- [Source Code on GitHub](${REPO})`,
    `- [GitHub Releases](${REPO}/releases)`,
    `- [Benchmarks Methodology](${REPO}/blob/main/docs/BENCHMARKS.md)`,
    `- [Discord Community](${DISCORD})`,
    `- [X / Twitter](${X_ACCOUNT})`,
    '',
  ]

  return new Response(lines.join('\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  })
}
