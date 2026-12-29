# Pled Remote Control (web/rc), built with Vite, served by nginx.
# Build from the repository root:
#   docker build -f web/rc/Dockerfile .
FROM node:26-alpine AS build
WORKDIR /src
COPY web/rc/package.json web/rc/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/rc/ .
RUN npm run build

FROM nginx:1.30.8-alpine
COPY web/rc/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /src/dist /usr/share/nginx/html
