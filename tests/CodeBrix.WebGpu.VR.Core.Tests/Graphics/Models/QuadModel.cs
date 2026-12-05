using System;
using System.IO;
using System.Text;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Models;

/// <summary>
/// A tiny glTF written for the tests: a 1 x 1 m quad facing +Z (texture coordinates, no material of its own) with ONE
/// morph target that moves it 10 m along +X, so that a weight of 1 takes it out of view.
/// </summary>
internal static class QuadModel
{
    /// <summary>Writes the glTF to a temporary file and returns its path (the caller deletes it).</summary>
    public static string Write()
    {
        float[] positions = { -0.5f, -0.5f, 0f, 0.5f, -0.5f, 0f, 0.5f, 0.5f, 0f, -0.5f, 0.5f, 0f };
        float[] normals = { 0f, 0f, 1f, 0f, 0f, 1f, 0f, 0f, 1f, 0f, 0f, 1f };
        float[] uvs = { 0f, 1f, 1f, 1f, 1f, 0f, 0f, 0f };
        ushort[] indices = { 0, 1, 2, 0, 2, 3 };
        float[] target = { 10f, 0f, 0f, 10f, 0f, 0f, 10f, 0f, 0f, 10f, 0f, 0f };
        using MemoryStream buffer = new MemoryStream();
        using (BinaryWriter w = new BinaryWriter(buffer, Encoding.UTF8, true))
        {
            foreach (float f in positions) w.Write(f);
            foreach (float f in normals) w.Write(f);
            foreach (float f in uvs) w.Write(f);
            foreach (ushort i in indices) w.Write(i);
            foreach (float f in target) w.Write(f);
        }

        string data = Convert.ToBase64String(buffer.ToArray());
        string json = """
{"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[{"mesh":0}],
"meshes":[{"primitives":[{"attributes":{"POSITION":0,"NORMAL":1,"TEXCOORD_0":2},"indices":3,"targets":[{"POSITION":4}]}],"weights":[0]}],
"buffers":[{"byteLength":188,"uri":"data:application/octet-stream;base64,DATA"}],
"bufferViews":[{"buffer":0,"byteOffset":0,"byteLength":48},{"buffer":0,"byteOffset":48,"byteLength":48},{"buffer":0,"byteOffset":96,"byteLength":32},{"buffer":0,"byteOffset":128,"byteLength":12},{"buffer":0,"byteOffset":140,"byteLength":48}],
"accessors":[{"bufferView":0,"componentType":5126,"count":4,"type":"VEC3","min":[-0.5,-0.5,0],"max":[0.5,0.5,0]},
{"bufferView":1,"componentType":5126,"count":4,"type":"VEC3"},
{"bufferView":2,"componentType":5126,"count":4,"type":"VEC2"},
{"bufferView":3,"componentType":5123,"count":6,"type":"SCALAR"},
{"bufferView":4,"componentType":5126,"count":4,"type":"VEC3","min":[10,0,0],"max":[10,0,0]}]}
""".Replace("DATA", data, StringComparison.Ordinal);
        string path = Path.Combine(Path.GetTempPath(), "codebrix-vr-quad-" + Guid.NewGuid().ToString("N") + ".gltf");
        File.WriteAllText(path, json);
        return path;
    }
}
