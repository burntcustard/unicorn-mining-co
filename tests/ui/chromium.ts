export const launchOptions = {
  executablePath: process.env.CHROME_BIN,
  headless: !process.env.UI_HEADFUL,
  args: ['--enable-unsafe-swiftshader'],
};
