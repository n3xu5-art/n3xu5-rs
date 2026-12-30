# shellcheck shell=bash
# For canary-sign.sh and canary-note.sh, which source it. They have `stop`, which says why nothing was made and ends.
#
#   sign_text <key> <text file> <signed file>
#
# gpg's own window can hold the keyboard and the mouse, and then a person cannot get to a password manager. So gpg never
# opens one: it uses a password that it has already, or the one we ask for here.
sign_text() {
  local key=$1 text=$2 out=$3 password
  export -n password # if the shell of the person exports one, gpg would get ours
  sign() {
    LC_ALL=C gpg --batch --quiet --yes --local-user "$key" --output "$out" "$@" --clearsign "$text" 2>"$out.why"
  }
  if ! sign --pinentry-mode error; then
    while :; do
      IFS= read -rsp "The password of the signing key: " password || stop "there was no password"
      echo >&2
      if [[ -z "$password" || "$password" =~ [[:cntrl:]] ]]; then
        echo "That is empty or has a control key in it. In a terminal, paste with Ctrl+Shift+V. Try again." >&2
        continue
      fi
      ! sign --pinentry-mode loopback --passphrase-fd 3 3< <(printf '%s' "$password") || break
      grep -qi 'bad passphrase' "$out.why" || { cat "$out.why" >&2; stop "gpg did not sign it"; }
      echo "That is not the password. Try again, or stop with Ctrl+C." >&2
    done
  fi
}
