// Films a test: one shot after another, from any page, each with a caption below the picture. Cuts between the shots
// leave out the time when nothing happens. One picture is enough proof, so the film has a low frame rate.
import {execFile} from 'node:child_process'
import {mkdir, mkdtemp, rm} from 'node:fs/promises'
import {tmpdir} from 'node:os'
import {join} from 'node:path'
import {promisify} from 'node:util'

const FPS = 5
const SIZE = {width: 1440, height: 810}
const STRIP = {width: SIZE.width, height: 70}
const ffmpeg = args => promisify(execFile)('ffmpeg', ['-v', 'error', '-y', ...args], {maxBuffer: 1 << 26})

export class Film {
  #folder
  #page = null
  #shots = []
  #captions

  /** CAPTIONS is a page for the strip with the text. The film never shows it. */
  static async create(captions) {
    const film = new Film()
    film.#folder = await mkdtemp(join(tmpdir(), 'groceries-film-'))
    film.#captions = captions
    await captions.setViewportSize(STRIP)
    await captions.setContent(`<body style="margin: 0; display: flex; align-items: center; height: 100vh; padding: 0 44px;
      background: #ffd60a; color: #1a1a1a; font: 600 27px 'Helvetica Neue', Helvetica, Arial, sans-serif; white-space: nowrap"></body>`)
    return film
  }

  /** Films PAGE from now on. */
  async shot(page, caption) {
    await this.cut()
    const name = join(this.#folder, String(this.#shots.length))
    await this.#captions.evaluate(text => { document.body.textContent = text }, caption)
    await this.#captions.screenshot({path: `${name}.png`})
    await page.bringToFront()
    await page.screencast.start({path: `${name}.webm`, size: SIZE, fps: FPS})
    await page.screencast.showActions({duration: 700, style: {title: 'display: none', highlight: 'outline: 4px solid #1a73e8; outline-offset: 2px; border-radius: 4px'}})
    this.#shots.push({name, start: performance.now()})
    this.#page = page
  }

  /** Stops filming until the next shot. */
  async cut() {
    if (!this.#page) return
    const shot = this.#shots.at(-1)
    shot.seconds = (performance.now() - shot.start) / 1000
    await this.#page.screencast.stop()
    this.#page = null
  }

  /** Puts the shots together as film.mp4 and film.gif. */
  async develop(folder) {
    await this.cut()
    await mkdir(folder, {recursive: true})
    const inputs = this.#shots.flatMap(({name}) => ['-i', `${name}.webm`, '-i', `${name}.png`])
    // The recorder adds a second to the end of each shot.
    const strips = this.#shots.map(({seconds}, i) =>
      `[${2 * i}]trim=duration=${seconds},fps=${FPS},setsar=1,pad=${SIZE.width}:${SIZE.height + STRIP.height}[top${i}];[top${i}][${2 * i + 1}]overlay=0:${SIZE.height}[shot${i}]`)
    const all = `${this.#shots.map((_, i) => `[shot${i}]`).join('')}concat=n=${this.#shots.length},format=yuv420p`
    const film = join(folder, 'film.mp4')
    await ffmpeg([...inputs, '-filter_complex', [...strips, all].join(';'), '-movflags', '+faststart', film])
    await ffmpeg(['-i', film, '-filter_complex',
      'fps=4,scale=960:-2:flags=lanczos,split[a][b];[a]palettegen=max_colors=64:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle',
      join(folder, 'film.gif')])
    await rm(this.#folder, {recursive: true})
  }
}
