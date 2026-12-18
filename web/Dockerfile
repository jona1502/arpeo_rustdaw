# Build context is the repository root: the roadmap page reads ../docs/project/ROADMAP.md.
# docker build -f web/Dockerfile .
FROM node:26-alpine AS deps
WORKDIR /repo/web
COPY web/package.json web/package-lock.json ./
RUN npm ci

FROM node:26-alpine AS build
WORKDIR /repo/web
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1
# NEXT_PUBLIC_* is baked in at build time.
ARG NEXT_PUBLIC_SITE_URL=https://arpeo.muhrindustries.com
ENV NEXT_PUBLIC_SITE_URL=$NEXT_PUBLIC_SITE_URL
COPY --from=deps /repo/web/node_modules ./node_modules
COPY web/ ./
COPY docs/project/ROADMAP.md /repo/docs/project/ROADMAP.md
RUN npm run build && npm prune --omit=dev

FROM node:26-alpine
WORKDIR /repo/web
ENV NODE_ENV=production NEXT_TELEMETRY_DISABLED=1 PORT=3000 HOSTNAME=0.0.0.0
COPY --from=build /repo/docs/project/ROADMAP.md /repo/docs/project/ROADMAP.md
COPY --from=build --chown=node:node /repo/web ./
USER node
EXPOSE 3000
CMD ["node_modules/.bin/next", "start"]
