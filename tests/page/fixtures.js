// What each test gets: its own fake stores, the real tool with an empty data folder, and a browser that finds the fake
// stores at the addresses of the real ones.
import {test as base, expect} from '@playwright/test'
import {spawn} from 'node:child_process'
import {mkdir, mkdtemp, readFile, rm, symlink} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {createInterface} from 'node:readline'
import {fileURLToPath} from 'node:url'

export {expect}

const BUILD = fileURLToPath(new URL('../../target/debug/', import.meta.url))
export const STORES = ['treichel', 'guanabara-dom-pedro', 'guanabara-d-almeida', 'gb-mix', 'nicolini', 'peruzzo', 'stok-center']

/** The fake stores of tests/stores, as the program examples/stores.rs runs them. */
class Stores {
  constructor(address) { this.address = address }

  async #ask(path, method = 'POST', body) {
    const answer = await fetch(this.address + path, {method, body: JSON.stringify(body)})
    if (!answer.ok) throw new Error(`${method} ${path} gives ${answer.status}`)
    return answer.text()
  }

  /** The carts, and the requests that no store knows. */
  state = async () => JSON.parse(await this.#ask('/_state', 'GET'))
  /** The Cookie header of a customer who is signed in. */
  cookies = store => this.#ask(`/_cookies/${store}`, 'GET')
  /** The user pays on the website, so the cart is empty afterwards. */
  pay = store => this.#ask(`/_pay/${store}`)
  empty = store => this.#ask(`/_empty/${store}`)
  refuse = store => this.#ask(`/_refuse/${store}`)
  /** Changes the price or the stock of a product. */
  set = change => this.#ask('/_set', 'POST', change)
  /** Where the fake stores have the page of a real address. */
  find = address => address.replace('https://', `${this.address}/`)
}

/** The real tool. Its shell has no other program that can change something, because a live agent uses it too. */
class Tool {
  constructor(folder, stores) {
    this.folder = folder
    this.env = {PATH: join(folder, 'bin'), HOME: folder, XDG_DATA_HOME: join(folder, 'data'), GROCERIES_STORES_URL: stores.address}
  }

  static async create(stores) {
    const tool = new Tool(await mkdtemp(join(tmpdir(), 'groceries-page-')), stores)
    await mkdir(tool.env.PATH)
    await symlink(join(BUILD, 'groceries'), join(tool.env.PATH, 'groceries'))
    // `groceries open` calls the program "open", and the test opens the page itself.
    await symlink('/usr/bin/true', join(tool.env.PATH, 'open'))
    for (const name of ['grep', 'head', 'sort', 'tail']) await symlink(`/usr/bin/${name}`, join(tool.env.PATH, name))
    return tool
  }

  /** The command that starts the shell of the tool, for the line that comes after it. */
  shell = ['/bin/bash', '--noprofile', '--norc', '--restricted', '-c']

  /** Runs a line in the shell. Gives its status and what a terminal shows. */
  run(line, input = '') {
    return new Promise((resolve, reject) => {
      const [program, ...options] = this.shell
      const job = spawn(program, [...options, line], {cwd: this.folder, env: this.env})
      let output = ''
      for (const stream of [job.stdout, job.stderr]) stream.setEncoding('utf8').on('data', text => { output += text })
      job.on('error', reject)
      job.on('close', status => resolve({status, output}))
      job.stdin.end(input)
    })
  }

  /** Runs a line that has to work, and gives what it prints. */
  async must(line, input) {
    const {status, output} = await this.run(line, input)
    if (status !== 0) throw new Error(`${line}\n${output}`)
    return output
  }

  /** The address of the page. Waits until `groceries open` started it. */
  async page() {
    const file = join(this.env.XDG_DATA_HOME, 'groceries/site')
    let port
    await expect(async () => { port = (await readFile(file, 'utf8')).split(' ')[0] }, 'the page is open').toPass({timeout: 10_000})
    return `http://127.0.0.1:${port}/`
  }

  /** What the user does once: the sign-ins, the catalogues and the address. */
  async setUp(stores) {
    for (const store of STORES.filter(name => !['guanabara-dom-pedro', 'nicolini'].includes(name))) {
      await this.must(`groceries login ${store} --cookie`, await stores.cookies(store))
    }
    await this.must('groceries sync')
    await this.must('groceries address --cep 96010-300 --neighbourhood Centro')
  }

  async remove() {
    await this.run('groceries close')
    await rm(this.folder, {recursive: true, force: true})
  }
}

export const test = base.extend({
  stores: async ({}, use) => {
    const server = spawn(join(BUILD, 'examples/stores'), {stdio: ['pipe', 'pipe', 'inherit']})
    const {value: address} = await createInterface({input: server.stdout})[Symbol.asyncIterator]().next()
    const stores = new Stores(address)
    await use(stores)
    // The stores know catalogues, fees and carts, and no order. So this proves that the tool never tried to order.
    const {unknown} = await stores.state()
    server.stdin.end()
    expect(unknown, 'requests that no store knows').toEqual([])
  },

  tool: async ({stores}, use) => {
    const tool = await Tool.create(stores)
    await tool.setUp(stores)
    await use(tool)
    await tool.remove()
  },

  context: async ({context, stores}, use) => {
    const show = async (route, address) => route.fulfill({response: await route.fetch({url: stores.find(address)})})
    await context.route(/^https:/, route => show(route, route.request().url()))
    // The browser asks for the target of a redirect without a route, so this one follows it.
    await context.route(/^http:\/\/127\.0\.0\.1:\d+\/cart\//, async route => {
      const answer = await route.fetch({maxRedirects: 0})
      const {location} = answer.headers()
      return location ? show(route, location) : route.fulfill({response: answer})
    })
    await use(context)
  },
})
