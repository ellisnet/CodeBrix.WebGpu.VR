using System.Linq;
using System.Numerics;
using CodeBrix.WebGpu.VR.Graphics;
using SilverAssertions;
using Xunit;

namespace CodeBrix.WebGpu.VR.Core.Tests.Graphics.Water;

/// <summary>A water surface's CPU coverage (ported from the WebPlatform graphics crate's water/tests_shape_flow.rs): the shader's read, the ellipse and the outline.</summary>
public class WaterCoverageTests
{
    [Fact]
    public void Sample_reads_the_coverage_as_the_gpu_reads_it_bilinear_and_clamped()
    {
        //Arrange
        WaterCoverage grid = new WaterCoverage(4, 2);
        float[] values = { 0f, 0.2f, 0.6f, 1f, 1f, 0.6f, 0.2f, 0f };
        for (int i = 0; i < values.Length; i++) grid.Set(i % 4, i / 4, values[i]);

        //Act and Assert - at a cell centre: the cell; between two centres: halfway; beyond the outer centres: held
        grid.Cells[1].Should().Be((byte)51);
        grid.Get(1, 0).Should().BeApproximately(51f / 255f, 1e-7f);
        grid.Sample(new Vector2(0.375f, 0.25f)).Should().BeApproximately(grid.Get(1, 0), 1e-6f);
        grid.Sample(new Vector2(0.25f, 0.25f)).Should().BeApproximately(0.5f * (grid.Get(0, 0) + grid.Get(1, 0)), 1e-6f);
        grid.Sample(new Vector2(0f, 0f)).Should().BeApproximately(grid.Get(0, 0), 1e-6f);
        grid.Sample(new Vector2(1f, 1f)).Should().BeApproximately(grid.Get(3, 1), 1e-6f);
        grid.Sample(new Vector2(-3f, 0.25f)).Should().BeApproximately(grid.Get(0, 0), 1e-6f);
        grid.Sample(new Vector2(0.125f, 0.5f)).Should().BeApproximately(0.5f * (grid.Get(0, 0) + grid.Get(0, 1)), 1e-6f);
        grid.Sample(new Vector2(float.NaN, 0.5f)).Should().Be(0f);
        new WaterCoverage(0, 9999).Columns.Should().Be(1);
        new WaterCoverage(0, 9999).Rows.Should().Be(WaterCoverage.MaxCells);
    }

    [Fact]
    public void Ellipse_and_Polygon_are_water_inside_none_outside_and_half_on_the_line()
    {
        //Arrange
        Vector2[] square = { new Vector2(0f, 0f), new Vector2(4f, 0f), new Vector2(4f, 4f), new Vector2(0f, 4f) };
        Vector2[] outline = { new Vector2(0.1f, 0.1f), new Vector2(0.9f, 0.1f), new Vector2(0.9f, 0.5f), new Vector2(0.5f, 0.5f), new Vector2(0.5f, 0.9f), new Vector2(0.1f, 0.9f) };

        //Act
        WaterCoverage pool = WaterCoverage.Ellipse(64, 64, 4f);
        WaterCoverage pond = WaterCoverage.Polygon(80, 80, outline, 2f);

        //Assert - distances in cells
        WaterCoverage.EllipseDistance(new Vector2(5f, 0f), new Vector2(4f, 2f)).Should().BeApproximately(1f, 1e-5f);
        WaterCoverage.EllipseDistance(new Vector2(0f, 1f), new Vector2(4f, 2f)).Should().BeApproximately(-1f, 1e-5f);
        WaterCoverage.EllipseDistance(new Vector2(3f, 4f), new Vector2(2f)).Should().BeApproximately(3f, 1e-5f);
        WaterCoverage.EllipseDistance(Vector2.Zero, new Vector2(4f, 2f)).Should().BeLessThan(0f);
        WaterCoverage.PolygonDistance(new Vector2(2f, 1f), square).Should().BeApproximately(-1f, 1e-6f);
        WaterCoverage.PolygonDistance(new Vector2(6f, 2f), square).Should().BeApproximately(2f, 1e-6f);
        WaterCoverage.PolygonDistance(new Vector2(2f, 1f), square.Reverse().ToArray()).Should().Be(WaterCoverage.PolygonDistance(new Vector2(2f, 1f), square));
        WaterCoverage.EdgeCoverage(0f, 4f).Should().Be(0.5f);
        WaterCoverage.EdgeCoverage(-2f, 4f).Should().Be(1f);
        WaterCoverage.EdgeCoverage(2f, 4f).Should().Be(0f);
        WaterCoverage.EdgeCoverage(-0.1f, 0f).Should().Be(1f);
        WaterCoverage.EdgeCoverage(0.1f, 0f).Should().Be(0f);
        pool.Sample(new Vector2(0.5f)).Should().Be(1f);
        foreach (Vector2 corner in new[] { Vector2.Zero, new Vector2(1f, 0f), Vector2.One, new Vector2(0f, 1f), new Vector2(0.1f, 0.1f) }) pool.Sample(corner).Should().Be(0f);
        pool.Get(0, 32).Should().BeApproximately(0.5f - (1.5f / 4f), 3e-3f);
        pool.Sample(new Vector2(2f / 64f, 0.5f)).Should().BeApproximately(0.5f, 0.01f);
        pool.Sample(new Vector2(0.1f, 0.5f)).Should().Be(1f);
        pond.Sample(new Vector2(0.3f, 0.3f)).Should().Be(1f);
        pond.Sample(new Vector2(0.75f, 0.75f)).Should().Be(0f);
        pond.Sample(new Vector2(0.1f, 0.3f)).Should().BeApproximately(0.5f, 0.05f);
        WaterCoverage.Polygon(8, 8, outline.Take(2).ToArray(), 2f).Cells.ToArray().Should().OnlyContain(c => c == 0);
    }
}
