# A very small Arivu image: the program, its website and model, and the few
# files they need from Debian 13. Build it with tools/docker-build.sh, which makes
# build/arivu on this machine first. For arm64, run that script on an arm64
# machine: the program and the libraries must be for the same processor.

FROM debian:trixie-slim AS parts
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates tini
COPY build/arivu /tmp/arivu
# The AI calls start through /bin/sh with env, timeout and rm (web/jobs.blood).
# tini is the first process, so that finished calls do not pile up as zombies.
RUN set -eu; \
    mkdir -p /out/bin /out/usr/bin /out/etc/ssl/certs /out/opt/arivu /state; \
    chmod 700 /state; \
    cp /tmp/arivu /out/opt/arivu/arivu; \
    cp /usr/bin/dash /out/bin/sh; \
    cp /usr/bin/env /usr/bin/timeout /usr/bin/rm /usr/bin/tini /out/usr/bin/; \
    cp /etc/ssl/certs/ca-certificates.crt /out/etc/ssl/certs/; \
    ldd /tmp/arivu /usr/bin/dash /usr/bin/env /usr/bin/timeout /usr/bin/rm /usr/bin/tini \
        | grep -o '/[^ :)]*\.so[^ :)]*' | sort -u \
        | while read -r lib; do cp -L --parents "$lib" /out/; done

FROM scratch
COPY --from=parts /out/ /
COPY --from=parts --chown=65532:65532 /state /state
COPY web/site /opt/arivu/web/site
COPY build/model /opt/arivu/model
ENV PATH=/usr/bin:/bin \
    ARIVU_BIND=0.0.0.0:9010 \
    ARIVU_STATE=/state \
    ARIVU_SITE=/opt/arivu/web/site \
    ARIVU_MODEL=/opt/arivu/model/arivu-embed-v1.bin
WORKDIR /opt/arivu
USER 65532:65532
EXPOSE 9010
VOLUME /state
ENTRYPOINT ["/usr/bin/tini", "--", "/opt/arivu/arivu"]
CMD ["serve"]
