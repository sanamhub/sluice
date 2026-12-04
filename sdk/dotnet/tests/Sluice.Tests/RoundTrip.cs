using Sluice;
using Xunit;

namespace Sluice.Tests;

public class RoundTrip
{
    [Fact]
    public void A_file_sent_through_csharp_arrives_whole()
    {
        var dir = Directory.CreateTempSubdirectory("sluice-cs-");
        var source = Path.Combine(dir.FullName, "hello.txt");
        File.WriteAllText(source, "hello from C#");

        using var client = new SluiceClient(new ClientOptions(Home: Path.Combine(dir.FullName, "home")));
        using var send = client.Send([source]);
        var ticket = send.Ticket!;
        Assert.StartsWith("sluice1", ticket);

        var listed = client.Inspect(ticket);
        Assert.Contains(listed, e => e.Path == "hello.txt" && e.Size == 13);

        var output = Path.Combine(dir.FullName, "out");
        using var receive = client.Receive(ticket, output);
        using var outcome = receive.Wait();
        Assert.Equal("received", outcome.RootElement.GetProperty("outcome").GetString());
        Assert.Equal("hello from C#", File.ReadAllText(Path.Combine(output, "hello.txt")));
    }

    [Fact]
    public async Task Events_end_when_the_transfer_ends()
    {
        var dir = Directory.CreateTempSubdirectory("sluice-cs-");
        var source = Path.Combine(dir.FullName, "events.txt");
        File.WriteAllText(source, "events");
        using var client = new SluiceClient(new ClientOptions(Home: Path.Combine(dir.FullName, "home")));
        using var send = client.Send([source]);
        using var receive = client.Receive(send.Ticket!, Path.Combine(dir.FullName, "out"));
        var names = new List<string>();
        await foreach (var e in receive.EventsAsync(TestContext.Current.CancellationToken))
        {
            names.Add(e.RootElement.GetProperty("event").GetString()!);
        }
        Assert.NotEmpty(names);
        using var outcome = await receive.WaitAsync();
        Assert.Equal("received", outcome.RootElement.GetProperty("outcome").GetString());
    }

    [Fact]
    public void A_bad_ticket_is_a_policy_error()
    {
        var dir = Directory.CreateTempSubdirectory("sluice-cs-");
        using var client = new SluiceClient(new ClientOptions(Home: Path.Combine(dir.FullName, "home")));
        var error = Assert.Throws<SluiceException>(() => client.Receive("not-a-ticket", dir.FullName));
        Assert.NotEmpty(error.Message);
    }

    [Fact]
    public void The_version_is_the_native_librarys()
    {
        Assert.Matches(@"^\d+\.\d+\.\d+", SluiceClient.Version);
    }
}
