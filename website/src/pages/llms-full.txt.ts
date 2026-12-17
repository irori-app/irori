import type { APIRoute } from 'astro'
import { INSTALL, REPO, SITE, STORES, SYSTEMS } from '../data/site'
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

  const sections: string[] = [
    '# Irori (Full Documentation for LLMs)',
    '',
    `Source: ${SITE}/`,
    `Repository: ${REPO}`,
    `Index: ${SITE}/llms.txt`,
    '',
    `> ${en.site.description}`,
    '',
    '## Supported Stores and Sources',
    '',
    ...STORES.map((s) => `- ${s.name}: ${en.home.stores.notes[s.id]}`),
    '',
    `## Supported Emulated Systems (${SYSTEMS.length})`,
    '',
    SYSTEMS.join(', '),
    '',
    '## Installation Commands',
    '',
  ]

  for (const platform of ['linux', 'macos', 'windows'] as const) {
    sections.push(`### ${en.os[platform]}`, '')
    for (const opt of INSTALL[platform]) {
      const meta = en.download.options[opt.id]
      sections.push(`#### ${meta.label}`)
      if (meta.note) sections.push(meta.note)
      if (opt.commands.length) {
        sections.push('```sh', ...opt.commands, '```')
      }
      sections.push('')
    }
  }

  sections.push('## Home FAQ', '')
  for (const item of en.faq) {
    sections.push(`### ${item.q}`, '', item.a, '')
  }

  const appendCollection = (heading: string, prefix: string, list: typeof features | typeof guides | typeof comparisons | typeof docs) => {
    sections.push(`## ${heading}`, '')
    for (const entry of list) {
      const url = `${SITE}/${prefix}/${slugOf(entry.id)}/`
      sections.push(`### ${entry.data.title}`, '', `URL: ${url}`, `Summary: ${entry.data.description}`, '')
      if (entry.body) {
        sections.push(entry.body.trim(), '')
      }
    }
  }

  appendCollection('Features', 'features', features)
  appendCollection('Guides', 'guides', guides)
  appendCollection('Comparisons', 'compare', comparisons)
  appendCollection('Documentation', 'docs', docs)

  return new Response(sections.join('\n'), {
    headers: { 'Content-Type': 'text/plain; charset=utf-8' },
  })
}
