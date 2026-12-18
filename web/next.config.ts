import createMDX from "@next/mdx";
import type { NextConfig } from "next";

const isDev = process.env.NODE_ENV === "development";

/**
 * CSP ohne Nonce. Die Seiten werden statisch erzeugt (cacheComponents), ein
 * Nonce pro Anfrage über proxy.ts würde sie dynamisch rendern und das
 * CDN Caching beenden. Next.js schreibt aber Inline Skripte in jede Seite
 * (Bootstrap und RSC Flight Daten `self.__next_f.push`), deren Inhalt pro
 * Seite wechselt. Feste Hashes sind in der Konfiguration nicht möglich, und
 * experimental.sri deckt nur externe Skripte ab. Darum braucht `script-src`
 * `'unsafe-inline'`. Das schwächt den XSS Schutz, die Seite hat aber weder
 * Formulare noch Nutzereingaben, lädt nichts von Dritten (`default-src
 * 'self'`) und erlaubt kein `eval`. `style-src 'unsafe-inline'`: next/font
 * und Tailwind setzen Inline Styles. Schriften kommen per `next/font`
 * vom eigenen Host. `'unsafe-eval'` nur im Dev Modus (React Fehlerstacks).
 */
const csp = [
  "default-src 'self'",
  `script-src 'self' 'unsafe-inline'${isDev ? " 'unsafe-eval'" : ""}`,
  // style-src: Next.js und Tailwind erzeugen Inline-Styles (next/font, Orbs).
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' data:",
  "font-src 'self'",
  "connect-src 'self'",
  "object-src 'none'",
  "base-uri 'self'",
  "form-action 'self'",
  "frame-ancestors 'none'",
  ...(isDev ? [] : ["upgrade-insecure-requests"]),
].join("; ");

const securityHeaders = [
  { key: "Content-Security-Policy", value: csp },
  {
    key: "Strict-Transport-Security",
    value: "max-age=63072000; includeSubDomains",
  },
  { key: "X-Content-Type-Options", value: "nosniff" },
  { key: "X-Frame-Options", value: "DENY" },
  { key: "Referrer-Policy", value: "strict-origin-when-cross-origin" },
  {
    key: "Permissions-Policy",
    value:
      "accelerometer=(), camera=(), geolocation=(), gyroscope=(), magnetometer=(), microphone=(), payment=(), usb=()",
  },
];

const nextConfig: NextConfig = {
  async headers() {
    return [{ source: "/:path*", headers: securityHeaders }];
  },
  output: "standalone",
  cacheComponents: true,
  partialPrefetching: true,
  pageExtensions: ["ts", "tsx", "md", "mdx"],
  turbopack: {
    rules: {
      "*.css": {
        loaders: ["@tailwindcss/turbopack"],
        as: "*.css",
      },
    },
  },
};

const withMDX = createMDX({});

export default withMDX(nextConfig);
