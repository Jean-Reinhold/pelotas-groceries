import {defineConfig} from '@playwright/test'

export default defineConfig({
  outputDir: 'results/traces',
  forbidOnly: !!process.env.CI,
  reporter: process.env.CI ? [['list'], ['github']] : 'list',
  use: {
    channel: 'chrome',
    actionTimeout: 10_000,
    viewport: {width: 1440, height: 810},
    timezoneId: 'America/Sao_Paulo',
    trace: 'retain-on-failure',
    // No name leads anywhere, so a test cannot reach a real store by mistake.
    launchOptions: {args: ['--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1']},
  },
})
