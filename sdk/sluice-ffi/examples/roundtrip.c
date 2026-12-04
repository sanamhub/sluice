/* Sends a file and receives it again through the C ABI, as the sdk workflow runs it. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "sluice.h"

static int fail(const char *what, char *error) {
  fprintf(stderr, "%s: %s\n", what, error ? error : "(no detail)");
  sluice_string_free(error);
  return 1;
}

int main(void) {
  char dir[] = "/tmp/sluice-c-XXXXXX";
  if (!mkdtemp(dir)) return 1;
  char source[256], out[256], config[512], paths[512];
  snprintf(source, sizeof source, "%s/hello.txt", dir);
  snprintf(out, sizeof out, "%s/out", dir);
  snprintf(config, sizeof config, "{\"home\":\"%s/home\"}", dir);
  snprintf(paths, sizeof paths, "[\"%s\"]", source);
  FILE *f = fopen(source, "w");
  fputs("hello from C", f);
  fclose(f);

  char *error = NULL;
  SluiceClient *client = sluice_client_new(config, &error);
  if (!client) return fail("client", error);
  SluiceTransfer *send = sluice_send(client, paths, NULL, &error);
  if (!send) return fail("send", error);
  char *ticket = sluice_transfer_ticket(send);
  SluiceTransfer *recv = sluice_receive(client, ticket, out, NULL, &error);
  if (!recv) return fail("receive", error);
  for (char *event; (event = sluice_transfer_next_event(recv, 2000)) != NULL;) {
    printf("event %s\n", event);
    sluice_string_free(event);
  }
  char *outcome = sluice_transfer_wait(recv, &error);
  if (!outcome) return fail("wait", error);
  printf("outcome %s\n", outcome);
  int ok = strstr(outcome, "\"received\"") != NULL;
  sluice_string_free(outcome);
  sluice_string_free(ticket);
  sluice_transfer_free(recv);
  sluice_transfer_free(send);
  sluice_client_free(client);
  printf("sluice %s: %s\n", sluice_version(), ok ? "ok" : "FAILED");
  return ok ? 0 : 1;
}
