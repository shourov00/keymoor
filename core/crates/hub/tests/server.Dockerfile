# A server to try the installation on, used by scripts/test-hub.sh.
FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus openssh-server sudo ca-certificates curl cron procps \
  && useradd -m -s /bin/bash -G sudo worker && echo 'worker:only-for-this-test' | chpasswd \
  && mkdir -p /root/.ssh /home/worker/.ssh && chmod 700 /root/.ssh /home/worker/.ssh && chown worker /home/worker/.ssh
# The container shares its kernel with Docker. A package that registers a file format (python3
# does) would otherwise make systemd wipe Docker's own list, and with it the emulation of other
# processors on this machine until Docker is restarted.
RUN ln -sf /dev/null /etc/systemd/system/systemd-binfmt.service && ln -sf /dev/null /etc/systemd/system/proc-sys-fs-binfmt_misc.automount
COPY id.pub /root/.ssh/authorized_keys
COPY --chown=worker id.pub /home/worker/.ssh/authorized_keys
STOPSIGNAL SIGRTMIN+3
CMD ["/sbin/init"]
