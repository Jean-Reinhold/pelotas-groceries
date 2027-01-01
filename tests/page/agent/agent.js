// The agent of the film. Both kinds give the same events: {say}, {run}, and {output, status} after each run.
import {spawn} from 'node:child_process'
import {mkdir, readFile, symlink, writeFile} from 'node:fs/promises'
import {join} from 'node:path'
import {createInterface} from 'node:readline'
import {fileURLToPath} from 'node:url'

const SESSION = new URL('session.json', import.meta.url)
const SKILL = fileURLToPath(new URL('../../../skills/groceries', import.meta.url))

/** Says and runs again what a real agent said and ran. The tool and the stores answer now, so a changed answer shows. */
export async function* replay(request, tool) {
  const session = JSON.parse(await readFile(SESSION, 'utf8'))
  if (session.request !== request) throw new Error('The recorded session has another request. Record a new one with: npm run agent')
  for (const {say, run, fails = false} of session.steps) {
    if (say) {
      yield {say}
      continue
    }
    yield {run}
    const {status, output} = await tool.run(run)
    if ((status !== 0) !== fails) {
      throw new Error(`The recorded session no longer fits. Record a new one with: npm run agent\n${run}\n${output}`)
    }
    yield {output, status}
  }
}

/** Lets Claude Code do the job with the skill, and saves the session for the replay. */
export async function* live(request, tool) {
  await mkdir(join(tool.folder, '.claude/skills'), {recursive: true})
  await symlink(SKILL, join(tool.folder, '.claude/skills/groceries'))
  const [command, ...args] = [process.execPath, fileURLToPath(new URL('shell.js', import.meta.url)), ...tool.shell]
  const shell = {command, args, env: tool.env}
  const agent = spawn('claude', [
    '--print', request, '--output-format', 'stream-json', '--verbose', '--no-session-persistence',
    // Nothing from the computer of whoever runs this: no settings, no other skill, no other tool.
    '--setting-sources', 'project', '--strict-mcp-config', '--mcp-config', JSON.stringify({mcpServers: {shell}}),
    '--tools', 'Skill', '--allowedTools', 'Skill', 'mcp__shell__bash',
  ], {cwd: tool.folder, stdio: ['ignore', 'pipe', 'inherit']})
  const ended = new Promise((resolve, reject) => agent.on('error', reject).on('close', resolve))
  const steps = []
  let model, result
  for await (const line of createInterface({input: agent.stdout})) {
    const event = JSON.parse(line)
    model ??= event.model
    result = event.result
    const parts = event.message?.content
    for (const part of Array.isArray(parts) ? parts : []) {
      if (part.type === 'text' && event.type === 'assistant') {
        steps.push({say: part.text})
        yield {say: part.text}
      } else if (part.type === 'tool_use' && part.name === 'mcp__shell__bash') {
        steps.push({run: part.input.command, id: part.id})
        yield {run: part.input.command}
      } else if (part.type === 'tool_result') {
        const step = steps.find(({id}) => id === part.tool_use_id)
        // The answer to the skill tool is the skill itself.
        if (!step) continue
        if (part.is_error) step.fails = true
        yield {output: [part.content].flat().map(({text}) => text).join(''), status: part.is_error ? 1 : 0}
      }
    }
  }
  const status = await ended
  if (status !== 0) throw new Error(`claude ended with status ${status}: ${result}`)
  const session = {request, model, recorded: new Date().toISOString().slice(0, 10), steps: steps.map(({id, ...step}) => step)}
  await writeFile(SESSION, `${JSON.stringify(session, null, 2)}\n`)
}
