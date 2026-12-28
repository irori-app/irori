import events from '../../../crates/extensions/fixtures/hooks.json'
import methods from '../../../crates/extensions/fixtures/host.json'

export type Contract = {
  key: string
  grant: string
  input: unknown
  output: unknown
  ms?: number
}
export const hooks: Contract[] = events
export const host: Contract[] = methods
export const fragment = (key: string) => 'api-' + key.replaceAll('.', '-')
export const sample = (item: Contract) => item.ms
  ? 'irori.registerHook("' + item.key + '", input => (' + JSON.stringify(item.output, null, 2) + '))'
  : 'await irori.callHost("' + item.key + '", ' + JSON.stringify(item.input, null, 2) + ')'
