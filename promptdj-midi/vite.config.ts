import { defineConfig } from 'vite';

export default defineConfig({
  server: {
    port: 3037,
    // The shared Material Symbols live one level up.
    fs: { allow: ['..'] },
  },
  build: {
    minify: 'oxc',
    target: 'es2023',
    rolldownOptions: {
      output: {
        // The app puts the one script and the one stylesheet into the page by these names.
        entryFileNames: 'assets/[name].js',
        assetFileNames: 'assets/[name].[ext]',
        codeSplitting: false,
      },
    },
  },
});
