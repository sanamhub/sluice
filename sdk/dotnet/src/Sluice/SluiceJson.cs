using System.Text.Json.Serialization;

namespace Sluice;

/// <summary>The JSON the binding sends and reads, generated at build time so trimming and AOT keep it.</summary>
[JsonSourceGenerationOptions(
    PropertyNamingPolicy = JsonKnownNamingPolicy.SnakeCaseLower,
    DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull)]
[JsonSerializable(typeof(ClientOptions))]
[JsonSerializable(typeof(SendOptions))]
[JsonSerializable(typeof(ReceiveOptions))]
[JsonSerializable(typeof(string[]))]
[JsonSerializable(typeof(List<Entry>))]
internal sealed partial class SluiceJson : JsonSerializerContext;
