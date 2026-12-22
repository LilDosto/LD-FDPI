/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  theme: {
    extend: {
      colors: {
        // Correct LD FDPI mark: lacivert tile, black glass panes, ice-blue tubes, silver LD.
        fluent: {
          bg: "#090f18",
          surface: "#101a28",
          card: "#152131",
          border: "#26374b",
          accent: "#8fe3f5",
          accentHover: "#67c7e8",
          success: "#68a994",
          warning: "#d3a45f",
          danger: "#c87575"
        },
        slate: {
          50: "#f4f8fc",
          100: "#e6eef7",
          200: "#cbd8e5",
          300: "#a3b4c7",
          400: "#758ba3",
          500: "#4f657e",
          600: "#33475f",
          700: "#223247",
          800: "#162231",
          900: "#0e1621",
          950: "#070c14"
        },
        blue: {
          50: "#eef8fd",
          100: "#d8f0fa",
          200: "#b7e3f4",
          300: "#8fd2ec",
          400: "#6bb9dd",
          500: "#4b96bd",
          600: "#39779c",
          700: "#2b5b79",
          800: "#204459",
          900: "#173344",
          950: "#0c1f2b"
        },
        cyan: {
          50: "#f2fbfe",
          100: "#e0f7fd",
          200: "#c9edfa",
          300: "#a5ddf3",
          400: "#8fe3f5",
          500: "#67c7e8",
          600: "#3daacd",
          700: "#2c839f",
          800: "#226477",
          900: "#1a4b59",
          950: "#0d2a33"
        }
      },
      fontFamily: {
        sans: ['"Segoe UI Variable Display"', '"Segoe UI"', 'Inter', 'system-ui', 'sans-serif'],
        mono: ['"Cascadia Code"', '"JetBrains Mono"', 'Consolas', 'monospace']
      }
    },
  },
  plugins: [],
}
