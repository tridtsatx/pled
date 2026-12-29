# The Pled landing, built with Vite, served by nginx together with the installer script.
# Build from the repository root (the script lives in the relay crate):
#   docker build -f web/pled/Dockerfile --build-arg VITE_SITE_HOST=pled.sh .
FROM node:26-alpine AS build
WORKDIR /src
COPY web/pled/package.json web/pled/package-lock.json ./
RUN npm ci --no-audit --no-fund
COPY web/pled/ .
ARG VITE_SITE_HOST=pled.sh
ENV VITE_SITE_HOST=$VITE_SITE_HOST
ARG VITE_GOOGLE_SITE_VERIFICATION=
ENV VITE_GOOGLE_SITE_VERIFICATION=$VITE_GOOGLE_SITE_VERIFICATION
RUN npm run build

FROM nginx:1.30.8-alpine
COPY web/pled/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /src/dist /usr/share/nginx/html
COPY crates/pled-harness-relay/src/install.sh /usr/share/nginx/html/install.sh
COPY crates/pled-harness-relay/src/install.ps1 /usr/share/nginx/html/install.ps1
