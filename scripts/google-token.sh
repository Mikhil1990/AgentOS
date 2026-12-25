#!/bin/bash
# Prints a short-lived access token of the Google account in GNOME's Online Accounts (GNOME Settings).
# Himalaya and Calendula call it; the login itself stays in the keyring. Never run it where output is kept.
#   google-token.sh [email address]     needed only with more than one Google account
G=org.gnome.OnlineAccounts
prop() { busctl --user get-property $G "$1" "$G.$2" "$3" 2>/dev/null | cut -d'"' -f2; }
for a in $(busctl --user tree $G --list 2>/dev/null | grep '/Accounts/account_'); do
  [ "$(prop "$a" Account ProviderType)" = google ] || continue
  [ -z "$1" ] || [ "$(prop "$a" Account PresentationIdentity)" = "$1" ] || continue
  busctl --user call $G "$a" $G.Account EnsureCredentials >/dev/null || exit 1
  busctl --user call $G "$a" $G.OAuth2Based GetAccessToken | cut -d'"' -f2
  exit "${PIPESTATUS[0]}"
done
echo "No Google account in Online Accounts" >&2
exit 1
