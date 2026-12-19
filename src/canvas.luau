return function(host, imageOf, rgb)
	local ui = host.ui
	local function gradient(g)
		local grad = g:FindFirstChildOfClass("UIGradient")
		if not grad or not grad.Enabled then
			return nil
		end
		local colors, alpha = {}, {}
		for _, k in grad.Color.Keypoints do
			table.insert(colors, { k.Time, k.Value.R, k.Value.G, k.Value.B })
		end
		for _, k in grad.Transparency.Keypoints do
			table.insert(alpha, { k.Time, 1 - k.Value })
		end
		return { colors = colors, alpha = alpha, rotation = grad.Rotation, offset = { grad.Offset.X, grad.Offset.Y } }
	end
	return function(root, images)
		local items = {}
		local function paint(entry)
			local g, b = entry.obj, entry.box
			local p, n, s = entry.center, b.size, b.scale
			if n.X <= 0 or n.Y <= 0 then
				return
			end
			local radius = 0
			local corner = g:FindFirstChildOfClass("UICorner")
			if corner then
				local u = corner.CornerRadius
				radius = u.Scale * math.min(n.X, n.Y) + u.Offset * s
			end
			local grad = gradient(g)
			local function add(color, transparency)
				local item = {
					rect = { p.X, p.Y, n.X, n.Y },
					clip = entry.clip,
					rotation = entry.angle,
					radius = radius,
					color = rgb(color),
					opacity = 1 - transparency,
					gradient = grad,
				}
				table.insert(items, item)
				return item
			end
			if g.BackgroundTransparency < 1 then
				if g.BorderSizePixel > 0 and not corner then
					local border = add(g.BorderColor3, g.BackgroundTransparency)
					border.stroke = g.BorderSizePixel * s
					border.gradient = nil
				end
				add(g.BackgroundColor3, g.BackgroundTransparency)
			end
			if (g:IsA("ImageLabel") or g:IsA("ImageButton")) and g.ImageTransparency < 1 then
				local id = imageOf(g.ImageContent, images)
				if id then
					local item = add(g.ImageColor3, g.ImageTransparency)
					local o, z = g.ImageRectOffset, g.ImageRectSize
					item.image = id
					item.source = { o.X, o.Y, z.X, z.Y }
					item.mode = g.ScaleType.Name
				end
			end
			local stroke = g:FindFirstChildOfClass("UIStroke")
			if stroke and not stroke.Enabled then
				stroke = nil
			end
			if ui.isText(g) then
				local label, placeholder = ui.label(g, s)
				if stroke and stroke.ApplyStrokeMode.Name == "Contextual" then
					label.outline = {
						width = stroke.Thickness * s,
						color = rgb(stroke.Color),
						opacity = 1 - stroke.Transparency,
					}
					stroke = nil
				elseif g.TextStrokeTransparency < 1 then
					label.outline = {
						width = s,
						color = rgb(g.TextStrokeColor3),
						opacity = 1 - g.TextStrokeTransparency,
					}
				end
				if label.value ~= "" and (g.TextTransparency < 1 or (label.outline and label.outline.opacity > 0)) then
					add(if placeholder then g.PlaceholderColor3 else g.TextColor3, g.TextTransparency).text = label
				end
			end
			if stroke and stroke.Transparency < 1 then
				local item = add(stroke.Color, stroke.Transparency)
				item.stroke = stroke.Thickness * s
				item.gradient = gradient(stroke)
			end
		end
		local viewport = ui.walk(root, paint)
		if #items > 0 then
			return { viewport = { viewport.X, viewport.Y }, items = items }
		end
	end
end
