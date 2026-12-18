# Build context is the repository root: the roadmap page reads ../docs/project/ROADMAP.md at build time.
# docker build -f web/Dockerfile .
# Base image pinned by digest (tag: node:26-alpine). Update the digest deliberately, e.g. via Renovate/Dependabot.
FROM node@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS deps
WORKDIR /repo/web
COPY web/package.json web/package-lock.json ./
RUN npm ci

FROM node@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33 AS build
WORKDIR /repo/web
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1
# NEXT_PUBLIC_* is baked in at build time.
ARG NEXT_PUBLIC_SITE_URL=https://arpeo.muhrindustries.com
ENV NEXT_PUBLIC_SITE_URL=$NEXT_PUBLIC_SITE_URL
COPY --from=deps /repo/web/node_modules ./node_modules
COPY web/ ./
COPY docs/project/ROADMAP.md /repo/docs/project/ROADMAP.md
# output: "standalone" (next.config.ts) writes a self-contained server to .next/standalone.
RUN npm run build

# Runtime image: only the standalone server, static assets and public/, no sources.
FROM node@sha256:5f34ae846dc28d3666d2929d94301a3cf79ca946c36f467525ee869dfb171e33
WORKDIR /app
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1 PORT=3000 HOSTNAME=0.0.0.0
COPY --from=build --chown=node:node /repo/web/.next/standalone ./
COPY --from=build --chown=node:node /repo/web/.next/static ./.next/static
COPY --from=build --chown=node:node /repo/web/public ./public
USER node
EXPOSE 3000
CMD ["node", "server.js"]
