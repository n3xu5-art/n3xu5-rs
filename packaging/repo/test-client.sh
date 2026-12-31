#!/usr/bin/env bash
# What a person types on each kind of system, for test.sh. It runs as root in a clean container.
# shellcheck disable=SC2046 # a list of keys becomes one word for each key
set -uo pipefail
ADDRESS="$1"
. /etc/os-release
export DEBIAN_FRONTEND=noninteractive
case " $ID ${ID_LIKE:-} " in *debian*) kind=apt ;; *suse*) kind=zypper ;; *arch*) kind=pacman ;; *) kind=dnf ;; esac
zypper=(zypper --non-interactive --gpg-auto-import-keys) # a person reads the number of the key and types "a"
case "$kind-$2" in
  # Without the network, the system's own repositories go, and one empty package stands for its libraries.
  apt-alone) rm -rf /etc/apt/sources.list /etc/apt/sources.list.d/* ;;
  dnf-alone) rm -f /etc/yum.repos.d/*; rpm -i --nosignature /test/system.rpm ;;
  zypper-alone) rm -rf /etc/zypp/repos.d/* /etc/zypp/services.d/*; rpm -i --nosignature /test/system.rpm ;;
  pacman-alone) sed -i '/^\[core\]/,$d' /etc/pacman.conf; pacman-key --init; pacman -U --noconfirm /test/system.pkg.tar.zst ;;
  pacman-real) pacman-key --init; pacman-key --populate archlinux ;;
  *-real) ;;

  # What the first people have: the .deb from GitHub, and settings in their home folder.
  apt-by-hand) apt-get update && apt-get install -y --no-install-recommends /test/first.deb && mkdir -p ~/.config/n3xu5 && echo mine >~/.config/n3xu5/test ;;

  apt-add) cp /test/site/n3xu5-repo.deb /tmp/ && apt-get install -y /tmp/n3xu5-repo.deb ;; # this small system has no curl
  dnf-add) dnf install -y "$ADDRESS/n3xu5-repo.rpm" ;;
  zypper-add) curl -fsS -o /tmp/n3xu5.asc "$ADDRESS/n3xu5.asc" && rpm --import /tmp/n3xu5.asc && zypper --non-interactive install "$ADDRESS/n3xu5-repo.rpm" ;;
  pacman-add) curl -f -o /tmp/n3xu5-repo.pkg.tar.zst "$ADDRESS/n3xu5-repo.pkg.tar.zst" && pacman -U --noconfirm /tmp/n3xu5-repo.pkg.tar.zst &&
    echo 'Include = /etc/pacman.d/n3xu5.conf' >>/etc/pacman.conf ;;

  apt-install) apt-get update && if dpkg -s n3xu5 >/dev/null 2>&1; then apt-get upgrade -y; else apt-get install -y n3xu5; fi ;;
  dnf-install) dnf install -y n3xu5 ;;
  zypper-install) "${zypper[@]}" install n3xu5 ;;
  pacman-install) pacman -Syu --noconfirm n3xu5 ;;

  # The add-on, the one name for the two, and only the app again. RUNBOOK-packages.md §6 has these commands.
  apt-swarm | apt-with-swarm) apt-get install -y "n3xu5-$2" ;;
  dnf-swarm | dnf-with-swarm) dnf install -y "n3xu5-$2" ;;
  zypper-swarm | zypper-with-swarm) "${zypper[@]}" install "n3xu5-$2" ;;
  pacman-swarm | pacman-with-swarm) pacman -S --noconfirm "n3xu5-$2" ;;
  apt-no-swarm) apt-get install -y n3xu5 n3xu5-swarm- && apt-get autoremove -y ;;
  dnf-no-swarm) dnf remove -y --setopt=clean_requirements_on_remove=False n3xu5-swarm ;; # or dnf removes the app too, if n3xu5-with-swarm brought it
  zypper-no-swarm) "${zypper[@]}" remove n3xu5-swarm ;;
  pacman-no-swarm) pacman -Rc --noconfirm n3xu5-swarm ;;
  apt-nothing) apt-get purge -y n3xu5 ;;
  dnf-nothing) dnf remove -y n3xu5 ;;
  zypper-nothing) "${zypper[@]}" remove n3xu5 ;;
  pacman-nothing) pacman -R --noconfirm n3xu5 ;;

  # A normal update of the full system. The lists come again each time.
  apt-upgrade) apt-get update && apt-get dist-upgrade -y ;;
  dnf-upgrade) dnf upgrade -y --refresh ;;
  zypper-upgrade) "${zypper[@]}" refresh --force && "${zypper[@]}" update ;;
  pacman-upgrade) pacman -Syu --noconfirm ;;

  apt-version) dpkg-query -W -f '${db:Status-Status} ${Version}' "$3" | sed -n 's/^installed //p' ;;
  dnf-version | zypper-version) rpm -q "$3" >/dev/null && rpm -q --qf '%{VERSION}' "$3" ;;
  pacman-version) pacman -Q "$3" | sed 's/.* //; s/-1$//' ;;

  # rpm keeps each key for always, and dnf and zypper believe all of them. docs/RUNBOOK-packages.md, "Key 1 is stolen".
  dnf-forget | zypper-forget) rpm -e $(rpm -qa 'gpg-pubkey*' | grep -i "$3") && { [[ "$kind" = zypper ]] || dnf clean all; } ;;
  *-forget) ;;

  apt-remove) apt-get purge -y n3xu5-repo ;;
  dnf-remove) dnf remove -y n3xu5-repo ;;
  zypper-remove) "${zypper[@]}" remove n3xu5-repo ;;
  pacman-remove) sed -i '/n3xu5.conf/d' /etc/pacman.conf; pacman-key --delete $(cut -d: -f1 /usr/share/pacman/keyrings/n3xu5-trusted) && pacman -R --noconfirm n3xu5-repo ;;
esac
