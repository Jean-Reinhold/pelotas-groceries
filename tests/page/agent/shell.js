// The only tool of a live agent: the shell of fixtures.js, as an MCP server. Claude Code starts this program.
// Its own shell reads the profile of whoever runs the test, and there `groceries` can be the real one.
import {spawnSync} from 'node:child_process'
import {createInterface} from 'node:readline'

const [program, ...options] = process.argv.slice(2)

const TOOL = {
  name: 'bash',
  description: 'Runs a command in bash and gives what it prints. It has groceries, grep, head, sort and tail.',
  inputSchema: {type: 'object', properties: {command: {type: 'string'}}, required: ['command']},
}

const answers = {
  initialize: ({protocolVersion}) => ({protocolVersion, capabilities: {tools: {}}, serverInfo: {name: 'shell', version: '1'}}),
  'tools/list': () => ({tools: [TOOL]}),
  'tools/call'({arguments: {command}}) {
    const {status, stdout, stderr} = spawnSync(program, [...options, command], {encoding: 'utf8'})
    return {content: [{type: 'text', text: stdout + stderr}], isError: status !== 0}
  },
}

for await (const line of createInterface({input: process.stdin})) {
  const {id, method, params} = JSON.parse(line)
  // A message without an ID wants no answer.
  if (id !== undefined) console.log(JSON.stringify({jsonrpc: '2.0', id, result: answers[method]?.(params) ?? {}}))
}
